use fused_compiler::compile_source;

fn failure(source: &str) -> fused_compiler::Error {
    match compile_source(source) {
        Ok(_) => panic!("unexpected success for {source}"),
        Err(error) => error,
    }
}

#[test]
fn braces_and_closing_tags_inside_rust_strings_are_preserved() {
    let source = r#"<script>
        let literal = state("</script>");
        // </script>
    </script>
    <div><p>{literal} {if true { "}" } else { "{" }}</p></div>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    assert!(compiled.rust.contains("</script>"));
}

#[test]
fn malformed_markup_reports_unicode_columns() {
    let source = "<div>\n  <p>λ🙂</span>\n</div>";
    let error = failure(source);
    assert_eq!(error.location(source), (2, 8));
    assert!(error.to_string().contains("</p>"));
}

#[test]
fn invalid_state_writes_are_rejected() {
    let error = failure(
        "<script>let x=state(1); let y=derived(x*2); fn click(){y += 1;}</script><p>{y}</p>",
    );
    assert!(error.to_string().contains("writable"));
}

#[test]
fn unsupported_inputs_are_diagnostics() {
    for source in [
        "<div><p></div>",
        "<p>{1 + }</p>",
        "<button onclick={missing}>go</button>",
        "<p>ok</p><style>p { width: 25vw; }</style>",
        "<p>ok</p><style>p { color: transparent; }</style>",
        "<script>let x=state(0);",
        "<div><p>{foo</p></div>",
        "<p>first</p><p>second</p>",
    ] {
        failure(source);
    }
}

#[test]
fn generated_lines_map_to_the_original_component() {
    let source = "<script>\nlet count=state(0);\nfn inc(){count+=1;}\n</script>\n<div><p>{count}</p><button onclick={inc}>Go</button></div>";
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let lines = compiled.rust.lines().collect::<Vec<_>>();
    for entry in compiled.map.lines() {
        let parts = entry
            .split_whitespace()
            .map(|n| n.parse::<usize>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(parts.len(), 3);
        let line = lines[parts[0] - 1];
        if line.contains("bound_text") {
            assert_eq!(&parts[1..], &[5, 10]);
        }
        if line.contains("Signal") {
            assert_eq!(&parts[1..], &[2, 1]);
        }
    }
    assert!(compiled.rust.contains("update"));
    assert!(!compiled.map.is_empty());
}

#[test]
fn literal_braces_in_text_are_escaped_for_format() {
    let source = "<script>let count=state(0);</script><p>a } b {count} c }</p>";
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    assert!(compiled.rust.contains("}}"));
}

#[test]
fn nested_backgrounds_and_radii_reach_the_renderer() {
    let output=compile_source("<div><div><p>hello</p></div></div><style>div {background: #112233; border-radius: 14px;} p {background: white; border-radius: 8px;}</style>").unwrap();
    let code = output.rust.replace(' ', "");
    assert_eq!(code.matches("surface(1122867u32,14f32)").count(), 2);
    assert!(code.contains("surface(16777215u32,8f32)"));
}

#[test]
fn slot_inside_control_flow_is_a_factory_call() {
    let source = "<script>let show=state(true);</script><div>{#if show}<slot />{/if}</div>";
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let compact = compiled.rust.replace(' ', "");
    assert!(compact.contains("(__fused_slot)()"));
}

#[test]
fn component_inputs_and_list_keys_are_checked() {
    for source in [
        "<script>let n=state(1); let x=derived(n*2);</script><Child bind:value={x} />",
        "<Child count={1} count={2} />",
        "<div>{#each rows as row}<p>{row}</p>{/each}</div>",
        "<div>{#if true}<p>hello</p>{/each}</div>",
        "<script>let title=prop();</script><p>{title}</p>",
    ] {
        failure(source);
    }
}

#[test]
fn interactive_states_outside_buttons_are_rejected() {
    for source in [
        "<div><p>x</p></div><style>div:hover { background: red; }</style>",
        "<p class=\"a\">x</p><style>.a:active { background: red; }</style>",
    ] {
        assert!(failure(source).to_string().contains("require a button"));
    }
}

#[test]
fn ineffective_styles_produce_located_warnings() {
    let source = "<div><Card /><p>x</p></div>\n<style>\np { border-radius: 4px; }\n.typo { width: 1px; }\nCard { width: 1px; }\n</style>";
    let warnings: Vec<_> = compile_source(source)
        .unwrap()
        .warnings
        .iter()
        .map(|w| (w.location(source).0, w.to_string()))
        .collect();
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(warnings[0].0 == 1 && warnings[0].1.contains("border-radius"));
    for (line, name) in [(4, ".typo"), (5, "Card")] {
        assert!(warnings.iter().any(|w| w.0 == line && w.1.contains(name)));
    }
    let clean = "<p>x</p><style>p { background: white; border-radius: 4px; }</style>";
    assert!(compile_source(clean).unwrap().warnings.is_empty());
}

#[test]
fn wrapped_source_lines_join_with_one_space() {
    let source = "<script>let n=state(1);</script><div><p>\n  first\r\n    second {n}\n  third\n</p><p>a   b</p></div>";
    let rust = compile_source(source).unwrap().rust;
    assert!(rust.contains(r#""first second {} third""#), "{rust}");
    assert!(rust.contains(r#""a   b""#));
}

#[test]
fn inputs_bind_a_writable_signal() {
    let source = "<script>let name=state(String::new()); fn go(){ name = String::new(); }</script><div><input bind:value={name} placeholder=\"Your name\" onsubmit={go} /></div><style>input { padding: 6px; border-color: #112233; } input:focus { background: #fff; outline-color: #445566; }</style>";
    let output = compile_source(source).unwrap();
    syn::parse_file(&output.rust).unwrap();
    assert!(output.warnings.is_empty());
    let code = output.rust.replace([' ', '\n'], "");
    for part in [
        "Element::input(name.clone(),",
        "border:1122867u32",
        "padding:6f32",
        "focus:16777215u32",
        ".placeholder(\"Yourname\")",
        ".on_submit(",
        ".outline(4478310u32)",
    ] {
        assert!(code.contains(part), "missing {part} in {code}");
    }
}

#[test]
fn invalid_inputs_are_diagnostics() {
    for (source, message) in [
        ("<input placeholder=\"x\" />", "requires bind:value"),
        (
            "<script>let a=state(1); let b=derived(a*2);</script><input bind:value={b} />",
            "bind:value requires",
        ),
        (
            "<script>let a=state(String::new());</script><input bind:value={a}>",
            "with `/>`",
        ),
        (
            "<script>let a=state(String::new());</script><input bind:value={a} onsubmit={nope} />",
            "declared function",
        ),
        (
            "<script>let a=state(String::new());</script><input bind:text={a} />",
            "bind:value",
        ),
        (
            "<p>x</p><style>p { border-color: red; }</style>",
            "require an input",
        ),
        (
            "<p>x</p><style>p:focus { outline-color: red; }</style>",
            "input or a button",
        ),
    ] {
        let error = failure(source).to_string();
        assert!(error.contains(message), "{error}");
    }
}
