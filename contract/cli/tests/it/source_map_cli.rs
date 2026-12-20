use super::diagnostics::{diagnostics, App};
use serde_json::{json, Value};
use std::fs;

#[test]
fn detailed_map_keeps_each_slot_fill_in_its_callers_branch() {
    let app = App::new("map-detail");
    app.write(
        "app.contract",
        r#"component App:
  state active = true
  state size = 16
  view:
    column:
      if active:
        Card():
          Wrapper()
          h2 "Title" font-size=24
      else:
        Card():
          Wrapper()
          text "Other" font-size=size
      match Load.Ready:
        Ready:
          if active:
            text "Plain"
        Failed:
          empty
        Waiting:
          empty

enum Load = Ready | Failed | Waiting

component Card:
  slot
  view:
    row:
      text "Caption"
      children

component Label:
  view:
    button "Label"

component Wrapper:
  view:
    Label()
"#,
    );
    let build = |flag| {
        let result = app.run(&["app.contract", "--json", flag, "-o", "app.plan"]);
        assert!(diagnostics(&result, 0).is_empty());
        let read = |file| fs::read(app.0.join(file)).unwrap();
        let map: Value = serde_json::from_slice(&read("app.plan.map.json")).unwrap();
        (map, [read("app.plan"), read("app.plan.admission.json")])
    };
    let (plain, outputs) = build("--map");
    let (map, detailed) = build("--map-detail");
    assert_eq!(outputs, detailed);
    assert!(plain["nodes"][0].get("tag").is_none());
    assert!(plain["nodes"][0].get("node_type").is_none());
    assert_eq!(plain["walk_steps"], map["walk_steps"]);
    assert!(plain.get("regions").is_none());
    let regions = map["regions"].as_array().unwrap();
    let nested = &regions[regions.len() - 3..];
    assert_eq!(nested[0]["tag"], "match");
    assert_eq!(nested[0]["line"], 14);
    assert_eq!(nested[0], nested[2]);
    assert_eq!(nested[1]["tag"], "if");
    assert_eq!(nested[1]["line"], 16);
    let nodes = &map["nodes"];
    assert_eq!(nodes[0]["tag"], "column");
    assert_eq!(nodes[0].get("parent"), Some(&Value::Null));
    assert_eq!(nodes[1]["tag"], "h2");
    assert_eq!(nodes[1]["props"]["accessibilityRole"], "heading");
    assert_eq!(nodes[1]["props"]["accessibilityHeadingLevel"], 2.0);
    assert_eq!(nodes[1]["styles"]["font_size"], 24.0);
    assert_eq!(nodes[2]["styles"]["font_size"], json!({"computed": true}));
    assert!(nodes[3]["styles"].get("font_size").is_none());
    assert_eq!(nodes[5]["parent"], 4);
    assert_eq!(nodes[6]["tag"], "button");
    assert_eq!(nodes[7]["tag"], "button");
    assert_eq!(nodes[7]["parent"], 6);
    assert_eq!(nodes[6]["node_type"], "Control");
    assert_eq!(nodes[7]["node_type"], "Text");
    let slot = &map["component_slots"][0];
    assert_eq!(slot["parent"], 4);
    let calls = map["component_uses"].as_array().unwrap();
    assert!(plain["component_uses"][0].get("chain").is_none());
    for (branch, line) in [7u32, 11].into_iter().enumerate() {
        let call = &calls[2 * branch + 1];
        assert_eq!(call["line"], line);
        assert_eq!(call["body"], nodes[4]["arm"]);
        let label = &calls[2 * branch];
        assert_eq!(label["line"], 38);
        assert_eq!(label["chain"][0]["line"], line + 1);
        assert_eq!(label["arm"], call["slot_arm"]);
        assert_eq!(label["body"], nodes[6]["arm"]);
        assert_eq!(call["body"], slot["body"]);
        assert_eq!(call["slot_arm"], nodes[branch + 1]["arm"]);
        let arm = &map["arms"][call["arm"].as_u64().unwrap() as usize];
        assert_eq!(arm["parent"], 0);
        assert_eq!(arm["index"], branch);
    }
}

#[test]
fn detailed_map_keeps_style_literals_at_the_call_that_supplied_them() {
    let app = App::new("map-args");
    let file = app.write(
        "app.contract",
        r#"component App:
  state live = 16
  view:
    column:
      Price(size=14)
      Price(size=19)
      Price(size=live)

component Price:
  props:
    size: number
  view:
    text "Price" font-size=size margin-top=(size + 1)
"#,
    );
    let (plan, map) = contract::compile_path_mapped(&file).unwrap();
    let doc: Value = serde_json::from_str(&map.detailed_plan_map(&plan, &plan.encode())).unwrap();
    let calls = &doc["component_uses"];
    assert_eq!(
        doc["nodes"][1]["styles"]["font_size"],
        json!({"computed":true})
    );
    let size = doc["nodes"][1]["style_params"]["font_size"]
        .as_str()
        .unwrap();
    assert_eq!(calls[0]["style_args"][size], 14.0);
    assert_eq!(calls[1]["style_args"][size], 19.0);
    assert!(doc["nodes"][1]["style_params"].get("margin_top").is_none());
    assert!(calls[2].get("style_args").is_none());
}

#[test]
fn map_cli_writes_a_matching_pair_and_preserves_it_on_compile_failure() {
    let app = App::new("map-cli");
    app.write("app.contract", "component App\n  view\n    text \"hi\"\n");
    let result = app.run(&["--map", "app.contract", "--json", "-o", "out.plan"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"[]\n");
    assert!(result.stderr.is_empty());
    let plan = fs::read(app.0.join("out.plan")).unwrap();
    let map = fs::read(app.0.join("out.plan.map.json")).unwrap();
    let json: Value = serde_json::from_slice(&map).unwrap();
    assert_eq!(json["digest"], contract::plan_digest(&plan));
    app.write("app.contract", "component App\n  view\n    text missing\n");
    assert_eq!(
        app.run(&["app.contract", "--map", "-o", "out.plan"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(fs::read(app.0.join("out.plan")).unwrap(), plan);
    assert_eq!(fs::read(app.0.join("out.plan.map.json")).unwrap(), map);
    for args in [
        vec!["app.contract", "--map"],
        vec!["app.contract", "--map-detail"],
        vec!["app.contract", "--map-detail", "--map", "-o", "out.plan"],
        vec!["app.contract", "--map", "--map", "-o", "out.plan"],
    ] {
        assert_eq!(app.run(&args).status.code(), Some(2));
    }
    assert_no_temporary_files(&app);
}

#[test]
fn map_write_failure_is_named_and_does_not_replace_the_previous_plan() {
    let app = App::new("map-output-error");
    app.write("app.contract", "component App\n  view\n    text \"new\"\n");
    app.write("out.plan", "previous bytes");
    fs::create_dir(app.0.join("out.plan.map.json")).unwrap();
    let output = app.run(&["app.contract", "--json", "--map", "-o", "out.plan"]);
    let errors = diagnostics(&output, 1);
    assert_eq!(errors[0]["id"], "contract-output-write");
    assert_eq!(errors[0]["file"], "out.plan.map.json");
    assert_eq!(fs::read(app.0.join("out.plan")).unwrap(), b"previous bytes");
    assert_no_temporary_files(&app);
}

fn assert_no_temporary_files(app: &App) {
    for entry in fs::read_dir(&app.0).unwrap() {
        assert!(!entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp"));
    }
}
