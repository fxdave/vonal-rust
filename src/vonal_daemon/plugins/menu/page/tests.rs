use super::*;

fn data(text: &str, loading: bool) -> Data {
    Data { text: text.into(), loading, ..Default::default() }
}

fn json(text: &str, loading: bool) -> Data {
    Data { is_json: true, ..data(text, loading) }
}

fn render_with(template: &str, text: &str) -> Vec<Component> {
    build_components(Some(template), &data(text, false))
}

fn labels(components: &[Component]) -> Vec<String> {
    components
        .iter()
        .map(|component| match component {
            Component::Row(row) => format!("{}={}", row.label, row.value),
            Component::Heading(text) => format!("# {text}"),
            Component::Text(text) => format!("text {text}"),
            Component::Error(text) => format!("error {text}"),
            other => format!("{other:?}"),
        })
        .collect()
}

fn row(component: &Component) -> &Row {
    match component {
        Component::Row(row) => row,
        other => panic!("{other:?}"),
    }
}

#[test]
fn plain_lines_without_a_template() {
    let rows = build_components(None, &data("a\n\n b\tc \r\nTom & Jerry <1>\n", false));
    assert_eq!(labels(&rows), ["a=a", " b\tc = b\tc ", "Tom & Jerry <1>=Tom & Jerry <1>"]);
}

#[test]
fn the_last_line_waits_for_its_end_while_loading() {
    assert_eq!(labels(&build_components(None, &data("a\nb", true))), ["a=a"]);
    assert_eq!(labels(&build_components(None, &data("a\nb", false))), ["a=a", "b=b"]);
}

#[test]
fn data_is_only_lines_without_json() {
    let template = "{% for line in lines %}<Row>{{ line }}</Row>{% endfor %}<Text>{{ items|length }} {{ data|length }}</Text>";
    assert_eq!(labels(&render_with(template, "x\ny\n")), ["x=x", "y=y", "text 0 0"]);
    let looks_like_json = "[draft] notes.txt\n{a}\n";
    assert_eq!(labels(&render_with(template, looks_like_json)), ["[draft] notes.txt=[draft] notes.txt", "{a}={a}", "text 0 0"]);
}

fn render_json(template: &str, text: &str) -> Vec<Component> {
    build_components(Some(template), &json(text, false))
}

#[test]
fn json_lines_are_items() {
    let template = "{% for item in items %}<Row value=\"{{ item.id }}\">{{ item.name }}</Row>{% endfor %}";
    let rows = render_json(template, "{\"id\": 1, \"name\": \"one\"}\n{\"id\": 2, \"name\": \"two\"}\n");
    assert_eq!(labels(&rows), ["one=1", "two=2"]);
}

#[test]
fn one_json_document_is_data_and_its_fields_are_variables() {
    let template = "<Heading>{{ title }}</Heading>{% for k, v in data.places | items %}<Row value=\"{{ v }}\">{{ k }}</Row>{% endfor %}";
    let rows = render_json(template, "{\"title\": \"Places\", \"places\": {\"Home\": \"/home\"}}");
    assert_eq!(labels(&rows), ["# Places", "Home=/home"]);
}

#[test]
fn templates_of_json_work_before_the_data_comes() {
    let template = "{% if loading %}<Text>Loading</Text>{% endif %}{% for k, v in data | items %}<Row>{{ k }}</Row>{% endfor %}";
    assert_eq!(labels(&build_components(Some(template), &json("", true))), ["text Loading"]);
    assert_eq!(labels(&build_components(Some(template), &json("{\"a\": 1, \"b\"", true))), ["text Loading"]);
    assert_eq!(labels(&render_json(template, "{\"a\": 1}")), ["a=a"]);
}

#[test]
fn broken_json_is_an_error() {
    let rows = render_json("<Text>x</Text>", "{\"a\": 1,");
    assert!(matches!(&rows[0], Component::Error(e) if e.starts_with("the data isn't JSON")), "{rows:?}");
}

#[test]
fn rows_of_files() {
    let dir = std::env::temp_dir().join(format!("vonal-menu-files-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("photos.png")).unwrap();
    let home = std::env::var("HOME").unwrap();
    let template = "{% for f in lines %}<Row file=\"{{ f }}\"/>{% endfor %}\
                    <Row file=\"a.pdf\" value=\"v\" icon=\"star\">Mine</Row>";
    let text = format!("{home}/a.PNG\n{home}/notes.txt\nphotos.png\n/x/Report.pdf\n/x/{home}/music.flac\n/x/noext\n");
    let data = Data { cwd: Some(dir.to_string_lossy().into()), ..data(&text, false) };
    let rows: Vec<(String, String, String)> = build_components(Some(template), &data)
        .iter()
        .map(|c| (row(c).label.clone(), row(c).value.clone(), row(c).icon_name_or_path.clone().unwrap()))
        .collect();
    let expected = [
        ("~/a.PNG".into(), format!("{home}/a.PNG"), "image-png,image-x-generic"),
        ("~/notes.txt".into(), format!("{home}/notes.txt"), "text-x-generic"),
        ("photos.png".into(), "photos.png".into(), "folder"),
        ("/x/Report.pdf".into(), "/x/Report.pdf".into(), "application-pdf,x-office-document"),
        (format!("/x/{home}/music.flac"), format!("/x/{home}/music.flac"), "audio-x-generic"),
        ("/x/noext".into(), "/x/noext".into(), "text-x-generic"),
        ("Mine".into(), "v".into(), "star"),
    ];
    let expected: Vec<(String, String, String)> = expected.into_iter().map(|(l, v, i)| (l, v, i.to_string())).collect();
    assert_eq!(rows, expected);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn values_are_escaped() {
    let template = "{% for line in lines %}<Row value=\"{{ line }}\" description='{{ line }}'>{{ line }}</Row>{% endfor %}";
    let rows = render_with(template, "Tom & Jerry <1>.mp4\n\"quoted\" it's a/b\n");
    assert_eq!(row(&rows[0]).value, "Tom & Jerry <1>.mp4");
    assert_eq!(row(&rows[0]).label, "Tom & Jerry <1>.mp4");
    assert_eq!(row(&rows[1]).description, "\"quoted\" it's a/b");
}

#[test]
fn data_which_looks_like_markup_is_escaped() {
    let rows = render_with("<Row>{{ lines[0] }}</Row>", "</Row><Row>x\n");
    assert_eq!(labels(&rows), ["</Row><Row>x=</Row><Row>x"]);
}

#[test]
fn every_component() {
    let template = r#"
        <!-- a comment -->
        <Heading>Places</Heading>
        <Text>Pick one</Text>
        <Image src="folder"/>
        <Row value="/home" icon="user-home" description="~" selected active="true" urgent="false">
          Home <Button value="term /home" key="Alt+t">Terminal</Button>
        </Row>
        <Row disabled>Trash</Row>
        <Button value="new">New</Button><Button>Quit</Button>
        <Select name="area" label="Area" options="Screen, Window" value="Window"/>
        <Select name="inc" multiple options="Shadow,Pointer" value="Shadow"/>
        <Checkbox name="copy" label="Copy" checked/>
        <Input name="delay" label="Delay" type="number" placeholder="seconds" value="3">
    "#;
    let c = render_with(template, "");
    assert_eq!(c[0], Component::Heading("Places".into()));
    assert_eq!(c[1], Component::Text("Pick one".into()));
    assert_eq!(c[2], Component::Image("folder".into()));
    let home = row(&c[3]);
    assert_eq!((home.label.as_str(), home.value.as_str(), home.description.as_str()), ("Home", "/home", "~"));
    assert_eq!(home.icon_name_or_path.as_deref(), Some("user-home"));
    assert!(home.selected && home.active && !home.urgent && !home.disabled);
    assert_eq!(home.buttons[0].value, "term /home");
    assert_eq!(home.buttons[0].key.unwrap().to_string(), "Alt+t");
    assert!(row(&c[4]).disabled);
    let Component::ButtonsInOneRow(buttons) = &c[5] else { panic!("{:?}", c[5]) };
    assert_eq!(buttons.iter().map(|b| b.value.as_str()).collect::<Vec<_>>(), ["new", "Quit"]);
    let fields: Vec<(&str, &Value)> = c[6..]
        .iter()
        .map(|c| match c {
            Component::Field(f) => (f.name.as_str(), &f.initial_answer),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        fields,
        [("area", &"Window".into()), ("inc", &vec!["Shadow"].into()), ("copy", &true.into()), ("delay", &"3".into())]
    );
    let Component::Field(Field { kind: FieldKind::Select { options, .. }, .. }) = &c[7] else { panic!() };
    assert_eq!(options, &["Shadow", "Pointer"]);
}

#[test]
fn errors_point_into_the_template() {
    let error = |template: &str| match &render_with(template, "a\nb\n")[..] {
        [Component::Error(error)] => error.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        error("<Heading>x</Heading>\n{% for l in lines %}\n  <Rwo>{{ l }}</Rwo>\n{% endfor %}"),
        "template line 3, column 3: unknown component <Rwo>, did you mean <Row>?"
    );
    assert_eq!(error("<Row\n  icn=\"x\">a</Row>"), "template line 2, column 3: <Row> has no attribute icn, did you mean icon?");
    assert_eq!(error("<Row icn=\"x\">a</Row>"), "template line 1, column 6: <Row> has no attribute icn, did you mean icon?");
    assert_eq!(
        error("<Row zzz>a</Row>"),
        "template line 1, column 6: <Row> has no attribute zzz, it can have value, file, icon, description, selected, disabled, active, urgent"
    );
    assert_eq!(error("<Row disabled=\"no\">a</Row>"), "template line 1, column 6: disabled is true or false, not \"no\"");
    assert_eq!(error("<Row>a</Text>"), "template line 1, column 7: expected </Row>, found </Text>");
    assert_eq!(error("<Row>a"), "template line 1, column 1: <Row> isn't closed");
    assert_eq!(error("hello"), "template line 1, column 1: text must be in a component, like <Text>hello</Text>");
    assert_eq!(error("<Row>a <Text>b</Text></Row>"), "template line 1, column 8: <Text> can't be in <Row>, it can have <Button>");
    assert_eq!(error("<Row><Button key=\"t\">T</Button></Row>"), "template line 1, column 18: \"t\" needs Ctrl or Alt, the key is for typing");
    assert_eq!(error("<Input label=\"x\"/>"), "template line 1, column 1: <Input> needs a name, the key of its answer");
    assert_eq!(error("{% for %}"), "template line 1: syntax error: unexpected end of block, expected in");
    let markup_made_by_template = "{{ '<' | safe }}{{ 'Bad/>' | safe }}";
    assert_eq!(error(markup_made_by_template), "rendered line 1, column 1: unknown component <Bad>\n  <Bad/>");
}

#[test]
fn templates_are_checked_before_the_data_comes() {
    assert!(check_template("<Row>{% if loading %}</Text>{% endif %}</Row>").unwrap_err().contains("found </Text>"));
    assert!(check_template("<Row>a</Row>").is_ok());
    let uses_field_of_json = "{% for k, v in places|items %}<Row>{{ k }}</Row>{% endfor %}";
    assert!(check_template(uses_field_of_json).is_ok());
    assert!(check_template("{{ x|nofilter }}").is_err());
}
