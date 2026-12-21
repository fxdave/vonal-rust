//! What the user lets a plugin do, in `[plugin_host.<name>]` of the config.
//! Everything else is denied: a plugin only gets its own data directory.

use std::path::{Path, PathBuf};

use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder};

use super::output::GuestOutput;
use crate::config::{ConfigBuilder, ConfigError, FromConfig, ToConfig};

/// Where a plugin's data directory is in the sandbox
pub const DATA_DIR: &str = "/data";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Capabilities {
    /// The programs it may start, `"*"` for any
    pub spawn: Vec<String>,
    /// TCP, UDP and name lookups
    pub network: bool,
    /// Directories it may read, at the same path in the sandbox
    pub read_dirs: Vec<String>,
    /// Directories it may read and write, at the same path in the sandbox
    pub write_dirs: Vec<String>,
}

impl Capabilities {
    /// Reads `[plugin_host.<name>]`, which is created with nothing allowed
    pub fn configure(builder: &mut ConfigBuilder, name: &str) -> Result<Self, ConfigError> {
        let mut capabilities = Self::default();
        builder.group("plugin_host", |builder| {
            builder.group(name, |builder| {
                let none = || Vec::<String>::new().to_config();
                capabilities.spawn = entry(builder, name, "spawn", none())?;
                capabilities.network = entry(builder, name, "network", false.to_config())?;
                capabilities.read_dirs = entry(builder, name, "read_dirs", none())?;
                capabilities.write_dirs = entry(builder, name, "write_dirs", none())?;
                Ok(())
            })
        })?;
        Ok(capabilities)
    }

    /// Whether the plugin `name` may start `program`
    pub fn may_run(&self, name: &str, program: &str) -> Result<(), String> {
        if self.spawn.iter().any(|allowed| allowed == "*" || allowed == program) {
            return Ok(());
        }
        Err(format!(
            "the plugin \"{name}\" isn't allowed to run \"{program}\". \
             The user can allow it with spawn = [\"{program}\"] under [plugin_host.{name}] in the config."
        ))
    }

    /// The sandbox of a plugin: its data directory, the allowed
    /// directories and network, its output to vonal's
    pub fn wasi(
        &self,
        name: &str,
        data_dir: &Path,
        stdout: GuestOutput,
        stderr: GuestOutput,
    ) -> Result<WasiCtx, String> {
        let mut builder = WasiCtxBuilder::new();
        builder
            .args(&[name])
            .stdout(stdout)
            .stderr(stderr)
            // the calls of a plugin are short, a thread for each file
            // operation would only slow them down
            .allow_blocking_current_thread(true);

        std::fs::create_dir_all(data_dir).map_err(|error| {
            format!("couldn't create its data directory {}: {error}", data_dir.display())
        })?;
        builder
            .preopened_dir(data_dir, DATA_DIR, FsPerms::ReadWrite)
            .map_err(|error| format!("couldn't open {}: {error}", data_dir.display()))?;

        let dirs = self
            .read_dirs
            .iter()
            .map(|dir| (dir, FsPerms::ReadOnly))
            .chain(self.write_dirs.iter().map(|dir| (dir, FsPerms::ReadWrite)));
        for (dir, perms) in dirs {
            let path = expand_home(dir);
            if !path.is_absolute() {
                return Err(format!(
                    "\"{dir}\" in [plugin_host.{name}] isn't an absolute path"
                ));
            }
            let guest_path = path.to_string_lossy().to_string();
            builder
                .preopened_dir(&path, guest_path, perms)
                .map_err(|error| format!("couldn't open \"{dir}\" for it: {error}"))?;
        }

        if self.network {
            builder
                .inherit_network()
                .allow_ip_name_lookup(true)
                .allow_tcp(true)
                .allow_udp(true);
        }
        Ok(builder.build())
    }
}

/// A setting of `[plugin_host.<name>]`, with the setting's full name in the error
fn entry<T: FromConfig>(
    builder: &mut ConfigBuilder,
    name: &str,
    key: &str,
    default: toml::Value,
) -> Result<T, ConfigError> {
    let value = match builder.get::<toml::Value>(key) {
        Some(value) => value,
        None => {
            builder.set(key, default.clone());
            default
        }
    };
    T::from_config(&value).ok_or_else(|| ConfigError::BadEntryError {
        name: "plugin_host",
        message: Some(format!("Wrong config file entry at plugin_host.{name}.{key}.")),
    })
}

/// `~/notes` is in the home directory
fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(rest),
            None => PathBuf::from(path),
        },
        None => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_allowed_by_default() {
        let mut builder = ConfigBuilder::default();
        let capabilities = Capabilities::configure(&mut builder, "todo").unwrap();
        assert_eq!(capabilities, Capabilities::default());
        assert!(capabilities.may_run("todo", "notify-send").is_err());

        // the defaults are written, so the user sees what can be allowed
        let mut written = None;
        builder
            .group("plugin_host", |builder| {
                builder.group("todo", |builder| {
                    written = builder.get::<toml::Value>("network");
                    Ok(())
                })
            })
            .unwrap();
        assert_eq!(written, Some(toml::Value::Boolean(false)));
    }

    #[test]
    fn reads_what_the_user_allowed() {
        let config: toml::Table = toml::from_str(
            r#"
            [plugin_host.todo]
            spawn = ["notify-send"]
            network = true
            read_dirs = ["/etc"]
            "#,
        )
        .unwrap();
        let mut builder = ConfigBuilder::default();
        builder.set("plugin_host", config["plugin_host"].clone());
        let capabilities = Capabilities::configure(&mut builder, "todo").unwrap();
        assert!(capabilities.network);
        assert_eq!(capabilities.read_dirs, vec!["/etc".to_string()]);
        assert!(capabilities.may_run("todo", "notify-send").is_ok());
        let error = capabilities.may_run("todo", "rm").unwrap_err();
        assert!(error.contains("spawn = [\"rm\"]"), "{error}");
        // another plugin doesn't get it
        let other = Capabilities::configure(&mut builder, "other").unwrap();
        assert!(other.may_run("other", "notify-send").is_err());
    }

    #[test]
    fn wrong_types_are_config_errors() {
        let config: toml::Table = toml::from_str("[plugin_host.todo]\nnetwork = \"yes\"").unwrap();
        let mut builder = ConfigBuilder::default();
        builder.set("plugin_host", config["plugin_host"].clone());
        let Err(ConfigError::BadEntryError { message, .. }) =
            Capabilities::configure(&mut builder, "todo")
        else {
            panic!("expected an error");
        };
        assert_eq!(
            message.as_deref(),
            Some("Wrong config file entry at plugin_host.todo.network.")
        );
    }

    #[test]
    fn any_program_with_a_star() {
        let capabilities = Capabilities {
            spawn: vec!["*".into()],
            ..Default::default()
        };
        assert!(capabilities.may_run("x", "anything").is_ok());
    }
}
