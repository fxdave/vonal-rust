use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Equation {
    #[serde(skip)]
    pub text: String,
    pub lhs: String,
    pub rhs: String,
    pub kind: EquationKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EquationKind {
    /// `y == f(x)`, `rhs` is `f(x)`
    #[default]
    YOfX,
    /// `x == f(y)`, `rhs` is `f(y)`
    XOfY,
    /// Anything else, like `x**2 + y**2 == 1`
    Implicit,
    /// A list, tuple or comprehension of equations, `rhs` is all of it.
    /// Python decides if it really is one, and the kind of each equation.
    List,
}

impl Equation {
    pub fn parse(expression: &str) -> Option<Self> {
        let Some(at) = find_only_top_level_equals(expression) else {
            return Self::parse_list(expression);
        };
        let lhs = expression[..at].trim();
        let rhs = expression[at + 2..].trim();
        if lhs.is_empty() || rhs.is_empty() {
            return None;
        }

        let lhs_names = names_outside_strings_and_attributes(lhs);
        let rhs_names = names_outside_strings_and_attributes(rhs);
        let uses = |name: &str| lhs_names.iter().chain(&rhs_names).any(|n| n == name);
        if !uses("x") && !uses("y") {
            return None;
        }
        let is_python_code = lhs_names.iter().chain(&rhs_names).any(|n| n == "lambda" || n == "for");
        if is_python_code {
            return None;
        }

        let only = |names: &Vec<String>, name: &str| names.iter().all(|n| n != name);
        let (kind, lhs, rhs) = if lhs == "y" && only(&rhs_names, "y") {
            (EquationKind::YOfX, lhs, rhs)
        } else if rhs == "y" && only(&lhs_names, "y") {
            (EquationKind::YOfX, rhs, lhs)
        } else if lhs == "x" && only(&rhs_names, "x") && rhs_names.iter().any(|n| n == "y") {
            (EquationKind::XOfY, lhs, rhs)
        } else if rhs == "x" && only(&lhs_names, "x") && lhs_names.iter().any(|n| n == "y") {
            (EquationKind::XOfY, rhs, lhs)
        } else {
            (EquationKind::Implicit, lhs, rhs)
        };

        Some(Self {
            text: expression.trim().to_string(),
            lhs: lhs.to_string(),
            rhs: rhs.to_string(),
            kind,
        })
    }

    /// Things like `[y == x**i for i in range(3)]` or `(y == x, y == -x)`:
    /// brackets around all of it, with `==` and `x` or `y` inside.
    fn parse_list(expression: &str) -> Option<Self> {
        let text = expression.trim();
        if !is_wrapped_in_brackets(text) || !text.contains("==") {
            return None;
        }
        let names = names_outside_strings_and_attributes(text);
        if !names.iter().any(|n| n == "x" || n == "y") || names.iter().any(|n| n == "lambda") {
            return None;
        }
        Some(Self {
            text: text.to_string(),
            lhs: String::new(),
            rhs: text.to_string(),
            kind: EquationKind::List,
        })
    }
}

/// Whether the first bracket closes at the very end, like `[...]` but not `(a) + (b)`.
fn is_wrapped_in_brackets(text: &str) -> bool {
    let bytes = text.as_bytes();
    let (Some(&first), Some(&last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    if !matches!((first, last), (b'[', b']') | (b'(', b')')) {
        return false;
    }
    let mut depth = 0;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'\'' | b'"' => quote = Some(c),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return i == bytes.len() - 1;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    false
}

/// `None` when there are more, too
fn find_only_top_level_equals(expression: &str) -> Option<usize> {
    let bytes = expression.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut found = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'\'' | b'"' => quote = Some(c),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b'=' if depth == 0 && bytes.get(i + 1) == Some(&b'=') => {
                    let before = if i > 0 { bytes[i - 1] } else { b' ' };
                    let after = bytes.get(i + 2).copied().unwrap_or(b' ');
                    if b"=!<>".contains(&before) || after == b'=' || found.is_some() {
                        return None;
                    }
                    found = Some(i);
                    i += 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    found
}

fn names_outside_strings_and_attributes(expression: &str) -> Vec<String> {
    let chars: Vec<char> = expression.chars().collect();
    let mut names = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != c {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
        } else if c.is_ascii_digit() {
            // like 1e5, 0x1f or 1.5j
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let is_attribute = chars[..start]
                .iter()
                .rev()
                .find(|c| !c.is_whitespace())
                .map_or(false, |c| *c == '.');
            if !is_attribute {
                names.push(chars[start..i].iter().collect());
            }
        } else {
            i += 1;
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(expression: &str) -> Option<EquationKind> {
        Equation::parse(expression).map(|e| e.kind)
    }

    #[test]
    fn detects_equations() {
        assert_eq!(kind("y == 3**x"), Some(EquationKind::YOfX));
        assert_eq!(kind("y==3**x"), Some(EquationKind::YOfX));
        assert_eq!(kind(" sin(x) == y "), Some(EquationKind::YOfX));
        assert_eq!(kind("y == 2"), Some(EquationKind::YOfX));
        assert_eq!(kind("x == y**2"), Some(EquationKind::XOfY));
        assert_eq!(kind("x**2 + y**2 == 1"), Some(EquationKind::Implicit));
        assert_eq!(kind("y**2 == x"), Some(EquationKind::XOfY));
        assert_eq!(kind("x == 3"), Some(EquationKind::Implicit));
        assert_eq!(kind("y == y**2 + x"), Some(EquationKind::Implicit));

        let e = Equation::parse("3**x == y").unwrap();
        assert_eq!((e.lhs.as_str(), e.rhs.as_str()), ("y", "3**x"));
    }

    #[test]
    fn ignores_non_equations() {
        assert_eq!(kind("1 == 1"), None);
        assert_eq!(kind("sin(x)"), None);
        assert_eq!(kind("x <= 1"), None);
        assert_eq!(kind("x != 1"), None);
        assert_eq!(kind("x >= 1"), None);
        assert_eq!(kind("y = 3"), None);
        assert_eq!(kind("y == x == 1"), None);
        assert_eq!(kind("(lambda x: x == 1)(1)"), None);
        assert_eq!(kind("lambda x: x == 1"), None);
        assert_eq!(kind("'x' == 'y'"), None);
        assert_eq!(kind("a.x == b.y"), None);
        assert_eq!(kind("0x1f == 31"), None);
        assert_eq!(kind("y =="), None);
        assert_eq!(kind("'==' + str(x)"), None);
    }

    #[test]
    fn detects_lists_of_equations() {
        assert_eq!(kind("[y == x**i for i in range(3)]"), Some(EquationKind::List));
        assert_eq!(kind("(y == sin(x), y == cos(x))"), Some(EquationKind::List));
        assert_eq!(kind(" [y == x, x**2 + y**2 == 1] "), Some(EquationKind::List));
        // only python knows that this one is plain python
        assert_eq!(kind("[x for x in range(3) if x == 1]"), Some(EquationKind::List));
        assert_eq!(
            Equation::parse("[y == x]").unwrap().text,
            "[y == x]".to_string()
        );
    }

    #[test]
    fn ignores_other_lists() {
        assert_eq!(kind("[1, 2] + [3]"), None);
        assert_eq!(kind("(y) + (x == 1)"), None);
        assert_eq!(kind("[a == b for a in range(3)]"), None);
        assert_eq!(kind("[x, y]"), None);
        assert_eq!(kind("[lambda x: x == 1]"), None);
        assert_eq!(kind("[']', x == 1]"), Some(EquationKind::List));
    }
}
