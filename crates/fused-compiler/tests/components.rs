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
