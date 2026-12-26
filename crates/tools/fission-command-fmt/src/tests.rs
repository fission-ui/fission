use super::rustfmt::Rustfmt;
use std::path::Path;

mod corpus;

#[test]
fn counter_formats_as_a_widget_tree() {
    let out = formatted(
        r#"fission_component!{pub Counter<State>view(_,s,cx){
let space=cx.view.env().theme.tokens.spacing.s;
}=>Column(gap:space,children:[Text(format!("Count: {}",s.count)),Button(key:"up",child:Text("Add"),on_press:reduce{s.count+=1;})])}"#,
    );
    assert_eq!(
        out,
        r#"fission_component! {
    pub Counter<State>
    view(_, s, cx) {
        let space = cx.view.env().theme.tokens.spacing.s;
    } => Column(
        gap: space,
        children: [
            Text(format!("Count: {}", s.count)),
            Button(key: "up", child: Text("Add"), on_press: reduce { s.count += 1; }),
        ],
    )
}
"#
    );
}

fn formatted(input: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/test_input.rs");
    let mut tool = Rustfmt::new("rustfmt".into(), "2021".into());
    let run = |tool: &mut Rustfmt, text: &str| {
        let rust = tool.format_buffer(&path, text).unwrap();
        tool.compose(&path, &rust).unwrap()
    };
    let first = run(&mut tool, input);
    let second = run(&mut tool, &first);
    assert_eq!(first, second, "formatting twice must not change the result");
    assert_eq!(
        tool.format_buffer(&path, &first).unwrap(),
        first,
        "must remain rustfmt-clean"
    );
    first
}

#[test]
fn setup_fields_bindings_and_child_lists() {
    let out = formatted(
        r#"
fission_component! {
pub TaskEditor<AppState>{props{task_id:u64}
state{expanded:bool=false}}
view(editor,state,cx){
let tokens=&cx.view.env().theme.tokens;
}=>Column(gap:tokens.spacing.m,children:[
Text(state.title.clone()).size(24.0).weight(700),
if editor.expanded{Text(state.description.clone())}
Button(key:"save",child:Text("Save"),on_press:reduce{state.save(editor.task_id);editor.expanded=false;})
]).padding_all(tokens.spacing.l)
}
"#,
    );
    assert!(out.contains("props {\n            task_id: u64,"));
    assert!(out.contains("expanded: bool = false,"));
    assert!(out
        .contains("view(editor, state, cx) {\n        let tokens = &cx.view.env().theme.tokens;"));
    assert!(out.contains("gap: tokens.spacing.m,"));
    assert!(out.contains("children: [\n"));
    assert!(out.contains("if editor.expanded {\n"));
    assert!(out.contains("editor.expanded = false;"));
    assert!(out.contains(".padding_all(tokens.spacing.l)"));
}

#[test]
fn avoid_formatting_comments_strings_macro_templates_and_skips() {
    let input = r##"
// fission_component! { this is not Rust }
const DOC: &str = "fission_component! { Widget() }";
macro_rules! template {
    () => {
        fission_component! { $not_a_component }
    };
}
#[rustfmt::skip]
fission_component! { untouched }
#[rustfmt::skip]
mod hidden {
    fission_component! { untouched }
}
fission::fission_component! {
    /// 中文 résumé
    pub Hello<()> view(_,_,_)=>Column(children:[
        // A comment before the child.
        Text("world"), // A trailing comment.
        /* preserve me */ Text("☕")
    ])
}
"##;
    let out = formatted(input);
    for marker in [
        "中文 résumé",
        "A comment before the child.",
        "A trailing comment.",
        "/* preserve me */",
        "$not_a_component",
        "☕",
    ] {
        assert_eq!(out.matches(marker).count(), 1, "{marker}");
    }
    assert_eq!(out.matches("{ untouched }").count(), 2);
    assert!(out.contains("view(_, _, _) => Column("));
    assert!(!out.contains("__fission_ignored"));
}

#[test]
fn embedded_rust_preserves_multiline_strings_and_does_not_confuse_punctuation() {
    let out = formatted(
        r##"
fission_component! {
    pub Example<()> |_,_,_|{
        let text=r#"☕ fission_component! { },
    first
  second
"#;
        let n=vec![2,3].iter().map(|x|x+1).sum::<i32>();
    }=>Text(format!("{text}: {n}")).size(if n>0 {18.0}else{14.0})
}
"##,
    );
    assert!(out.contains("☕ fission_component! { },\n    first\n  second\n\"#"));
    assert!(out.contains("|x| x + 1"));
    assert!(out.contains("|_, _, _| {"));
    assert!(out.contains("if n > 0"));
}

#[test]
fn patterns_effect_lifecycle_and_explicit_rust() {
    let out = formatted(
        r#"
fission_component! {
    Edit<State> using Drafts(state.key) {props {items:Vec<(String,u64)>}}
    view(editor,state,cx)=>Column(children:[
        for (name,id) in editor.items.iter(){Text(format!("{id} {name}"))}
        match state.value{Some(ref n) if *n>0=>Text("above"),_=>rust {Text::new("none").into()},}
        Switch(bind(on_toggle as Toggle):to(state.enabled),checked: read(state.enabled)),
        Button(key:"save",on_press:effect save(state.name.clone()){
            on_start{state.busy=true;}
            on_ok((name,id)){state.commit(name,id);}
            on_err(err){state.error=Some(err.to_string());}
        })
    ])
}
"#,
    );
    assert!(out.contains("items: Vec<(String, u64)>"));
    assert!(out.contains("for (name, id) in editor.items.iter() {"));
    assert!(out.contains("Some(ref n) if *n > 0 =>"));
    assert!(out.contains("bind(on_toggle as Toggle): to(state.enabled)"));
    assert!(out.contains("on_ok((name, id)) {"));
    assert!(out.contains("state.commit(name, id);"));
    assert!(out.contains("state.error = Some(err.to_string());"));
}

#[test]
fn legacy_syntax_and_named_view_are_kept() {
    let out = formatted(
        r#"
fission_component! {
    Legacy<State> { name:String, #[local_state(default = false)] open:bool }
    |c,_,_|=>Text(c.name)
}
fission_component! { Other<()> view(_,_,_)=>Text("hi") }
"#,
    );
    assert!(out.contains("#[local_state(default = false)]"));
    assert!(out.contains("|c, _, _| => Text(c.name)"));
    assert!(out.contains("view(_, _, _) => Text(\"hi\")"));
}

#[test]
fn comments_and_multiline_modifier_keep_their_context() {
    let out = formatted(
        r#"
fission_component! {
    ButtonRow<State> { #[local_state(default=1+2)] n:i32 }
    view(_,_,_)=>Row(children:[
        /* button order:
         *   confirm
         *   cancel
         */
        Text("Confirm") /* primary */ ,
        Text("Cancel"),
    ]).hover(PressableStyle{opacity:Some(0.9),..Default::default()})
}
"#,
    );
    assert!(out.contains("#[local_state(default = 1 + 2)]"));
    assert!(out.contains("/* button order:\n             *   confirm"));
    assert!(out.contains("Text(\"Confirm\") /* primary */,"));
    assert!(out.contains(".hover(PressableStyle {\n"));
    assert!(out.contains("..Default::default()\n        })"));
}

#[test]
fn rustfmt_fallback_on_long_literals_does_not_accumulate_indent() {
    let out = formatted(
        r#"
fission_component! {
    Banner<State>
    view(_, _, _) {
        let detail = (
            "This single string is deliberately longer than rustfmt's default line width and cannot be split by the formatter.",
            true,
        );
    } => Column(
        children: [
            Text::new("This single string is deliberately longer than rustfmt's default line width and cannot be split by the formatter.")
                .size(12.0)
                .max_lines(1),
            Text(detail.0),
        ],
    )
}
"#,
    );
    assert!(out.contains("\n                .size(12.0)"));
    assert!(out.contains("\n            true,"));
}

#[test]
fn nested_if_let_and_generic_state() {
    let out = formatted(
        r#"
mod controls {
    fission_component! {
        pub(crate) Avatar<ProfileState<Option<String>>> view(_,state,_)=>Column(children:[
        if let Some(name)=&state.name{Text(name.clone())}else if state.loading{Spinner()}else{Text("Guest")}
        ])
    }
}
"#,
    );
    assert!(out.contains("pub(crate) Avatar<ProfileState<Option<String>>>"));
    assert!(out.contains("view(_, state, _) => Column("));
    assert!(out.contains("if let Some(name) = &state.name {"));
    assert!(out.contains("} else if state.loading {"));
}

#[test]
fn shebang_and_crlf_do_not_shift_non_ascii_source() {
    let input = "#!/usr/bin/env run-cargo-script\r\n// 🍉\r\nfission_component! { Hello<()> view(_,_,_)=>Text(\"café\") }\r\n";
    let out = formatted(input);
    assert!(out.starts_with("#!/usr/bin/env run-cargo-script\r\n// 🍉\r\n"));
    assert!(out.contains("view(_, _, _) => Text(\"café\")\r\n"));
    assert!(!out.replace("\r\n", "").contains('\n'));
}

#[test]
fn skip_macro_directive_is_scoped_to_its_module() {
    let out = formatted(
        r#"
mod generated {
    #![rustfmt::skip::macros(fission_component)]
    fission_component! { leave_me_alone }
}
fission_component! { Hello<()> view(_,_,_)=>Text("hello") }
"#,
    );
    assert!(out.contains("fission_component! { leave_me_alone }"));
    assert!(out.contains("view(_, _, _) => Text(\"hello\")"));
}

#[test]
fn rejects_broken_component_before_splicing() {
    let mut tool = Rustfmt::new("rustfmt".into(), "2021".into());
    let result = tool.compose(
        Path::new("test.rs"),
        "fission_component! { Hello<()> view(_, _, _) => Text(child:) }",
    );
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("fission_component!"));
}
