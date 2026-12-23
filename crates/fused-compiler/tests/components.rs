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
    assert!(error.to_string().contains("read-only"));
}

#[test]
fn unsupported_inputs_are_diagnostics() {
    for source in [
        "<div><p></div>",
        "<p>{1 + }</p>",
        "<button onclick={missing}>go</button>",
        "<p>ok</p><style>p { width: 25vw; }</style>",
        "<p>ok</p><style>p { color: currentcolor; }</style>",
        "<script>let x=state(0);",
        "<div><p>{foo</p></div>",
        "<p>first</p><p>second</p>",
    ] {
        failure(source);
    }
}

#[test]
fn generated_tokens_map_to_the_original_component() {
    // Non-ASCII text before the code checks that offsets count bytes.
    let source = "<script>\n/* счёт */ let count=state(0);\nfn inc(){count+=step();}\nfn step2(){inc();}\n</script>\n<div>{#if count > 1}<p>шаг {count}</p>{/if}<button onclick={step2}>Go</button></div>";
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let mut mapped = Vec::new();
    for entry in compiled.map.lines() {
        let n = entry
            .split_whitespace()
            .map(|n| n.parse::<usize>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(n.len(), 4);
        if n[2] != n[3] && compiled.rust[n[0]..].starts_with("__fused") {
            assert!(source.is_char_boundary(n[2]) && source.is_char_boundary(n[3]));
        } else if n[2] != n[3] {
            assert_eq!(&compiled.rust[n[0]..n[1]], &source[n[2]..n[3]], "{entry}");
            mapped.push(n[2]);
        }
    }
    // Handlers, conditions and text inside branches keep exact positions.
    for code in ["step()", "inc();}", "> 1", "count}</p>", "step2}"] {
        let at = source.find(code).unwrap();
        assert!(mapped.contains(&at), "{code} is not mapped");
    }
}

#[test]
fn handlers_call_each_other_without_cycles() {
    let compile = |script: &str| {
        compile_source(&format!(
            "<script>{script}</script><button onclick={{go}}>x</button>"
        ))
    };
    // Declaration order does not matter; callees are generated first.
    let code = compile("fn go() { save(1); } fn save(id: u32) {}")
        .unwrap()
        .rust;
    assert!(code.find("let save").unwrap() < code.find("let go").unwrap());
    let error = failure(
        "<script>fn go() { save(); } fn save() { go(); }</script><button onclick={go}>x</button>",
    );
    assert!(
        error.to_string().contains("`go` -> `save` -> `go`"),
        "{error}"
    );
    let error = failure("<script>fn go(id: u32) {}</script><button onclick={go}>x</button>");
    assert!(error.to_string().contains("takes an argument"), "{error}");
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
fn handlers_support_statements_and_in_place_mutation() {
    let source = r#"<script>
        let items = state(vec![1_u32]);
        let draft = state(String::new());
        let sel = state(0_u32);

        fn add() {
            if draft.trim().is_empty() { return; }
            let title = draft.trim().to_owned();
            items.push((items.len() as u32, title));
            match sel {
                0 => sel = 1,
                _ => sel = 0,
            }
            for i in 0..3 { items.push(i); }
            while sel > 10 { sel -= 1; }
            draft = String::new();
        }
    </script>
    <div><button onclick={add}>Add</button></div>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let code = compiled.rust.replace(' ', "");
    assert!(code.contains("items.update("), "{code}");
    assert!(code.contains("draft.guard().trim"), "{code}");
    assert!(code.contains(".set("), "{code}");
    assert!(code.contains("batch(||"), "{code}");
}

#[test]
fn explicit_signal_api_passes_through_in_handlers() {
    let source = r#"<script>
        let count = state(0_u32);
        fn bump() { count.update(|v| *v += 1); let n = count.get(); count.set(n); }
    </script>
    <div><button onclick={bump}>Go</button></div>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let code = compiled.rust.replace(' ', "");
    assert!(code.contains("count.update(|v|*v+=1)"), "{code}");
    assert!(code.contains("count.get()"), "{code}");
    assert!(code.contains("count.set(n)"), "{code}");
    assert!(!code.contains("count.guard().get"), "{code}");
}

#[test]
fn else_branches_compile_for_if_and_each() {
    let source = r#"<script>
        let show = state(false);
        let items = state(vec![1_u32]);
    </script>
    <div>
        {#if show}<p>yes</p>{:else}<p>no</p>{/if}
        {#each items as item (item)}<p>{item}</p>{:else}<p>empty</p>{/each}
    </div>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let code = compiled.rust.replace(' ', "");
    assert!(code.contains("Element::either("), "{code}");
    assert!(code.contains("Element::keyed_else("), "{code}");
    assert!(code.contains("move||show.get()"), "{code}");
}

#[test]
fn init_runs_once_after_the_ui_is_built() {
    let source = r#"<script>
        let count = state(0_u32);
        fn init() { count = 1; }
        fn bump() { count += 1; }
    </script>
    <div><button onclick={bump}>Go</button></div>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let code = compiled.rust.replace(' ', "");
    assert!(code.contains("use::fused::prelude::*;"), "{code}");
    assert_eq!(code.matches("init()").count(), 1, "{code}");
    let ui = code.find("Ui::new").unwrap();
    let tail = code.rfind("__fused_ui").unwrap();
    assert!(ui < tail, "{code}");
}

#[test]
fn init_rejects_parameters() {
    let source = r#"<script>fn init(x: u32) {}</script><div></div>"#;
    assert!(compile_source(source).is_err());
}

#[test]
fn handler_locals_shadow_state_safely() {
    let source = r#"<script>
        let count = state(0_u64);
        fn go() {
            let count = 41_u64;
            count += 1;
            if count > 40 { return; }
        }
    </script>
    <div><button onclick={go}>Go</button></div>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    // The local `count` must not be rewritten to `count.get()`.
    assert!(
        !compiled.rust.contains("count.get() += 1"),
        "{}",
        compiled.rust
    );
}

#[test]
fn slot_inside_control_flow_is_a_factory_call() {
    let source = "<script>let show=state(true);</script><div>{#if show}<slot />{/if}</div>";
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let compact = compiled.rust.replace(' ', "");
    assert!(compact.contains("(__fused_slot)(::core::option::Option::None)"));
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
        "padding:[6f32,6f32,6f32,6f32]",
        "focus:16777215u32",
        ".placeholder(\"Yourname\")",
        ".on_submit(",
        ".outline(4478310u32)",
    ] {
        assert!(code.contains(part), "missing {part} in {code}");
    }
}

#[test]
fn flex_placement_padding_grow_and_border_compile() {
    let source = r#"<div class="box"><p>hi</p></div>
    <style>
        .box { align-items: flex-start; justify-content: flex-end; padding: 1px 2px 3px; flex-grow: 1; }
        p { border: 2px solid #ff0000; }
    </style>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let code = compiled.rust.replace(' ', "");
    for part in [
        ".align_items(::fused::prelude::Placement::Start)",
        ".justify_content(::fused::prelude::Distribution::End)",
        ".padded_sides(1f32,2f32,3f32,2f32)",
        ".grow(1f32)",
        ".bordered(2f32,16711680u32)",
    ] {
        assert!(code.contains(part), "missing {part} in {code}");
    }
}

#[test]
fn a_margin_on_one_side_leaves_the_others_at_zero() {
    let margin = |css: &str| {
        let source = format!("<p>hi</p><style>p {{ {css} }}</style>");
        let code = compile_source(&source).unwrap().rust.replace(' ', "");
        let (_, rest) = code.split_once(".margin(").unwrap();
        rest.replace("::fused::prelude::Length::", "")
    };
    assert!(margin("margin-top: 14px;").starts_with("Px(14f32),Px(0f32),Px(0f32),Px(0f32))"));
    // The usual way to push an element to the right.
    assert!(margin("margin-left: auto;").starts_with("Px(0f32),Px(0f32),Px(0f32),Auto)"));
}

#[test]
fn a_place_on_one_side_does_not_stretch_the_element() {
    let source = "<p>hi</p><style>p { position: absolute; left: 0; bottom: 4px; }</style>";
    let code = compile_source(source).unwrap().rust.replace(' ', "");
    let (_, rest) = code.split_once(".positioned(true,[").unwrap();
    let sides = rest.replace("::fused::prelude::Length::", "");
    assert!(sides.starts_with("Auto,Auto,Px(4f32),Px(0f32)]"), "{sides}");
}

#[test]
fn css_box_text_and_border_properties_compile() {
    let source = r#"<div class="box"><p class="t">hi</p><span class="x">yo</span></div>
    <style>
        .box {
            margin: 1px 2% auto; min-width: 50px; max-height: 80%;
            flex: 1 2 10px; align-self: center; aspect-ratio: 16 / 9;
            flex-wrap: wrap-reverse; align-content: space-between;
            column-gap: 4px; row-gap: 8px; overflow: clip;
            border-top: 1px solid #ff0000; border-right-width: 3px;
            outline: 2px solid #00ff00;
        }
        .t {
            text-align: center; font-weight: bold; font-family: "Segoe UI";
            line-height: 1.5; letter-spacing: 0.5px;
            text-decoration: underline line-through; white-space: nowrap;
        }
        .x { display: none; }
    </style>"#;
    let compiled = compile_source(source).unwrap();
    syn::parse_file(&compiled.rust).unwrap();
    let code = compiled.rust.replace(' ', "");
    for part in [
        ".margin(",
        ".min_size(",
        ".max_size(",
        ".shrink(2f32)",
        ".flex_basis(",
        ".align_self(::fused::prelude::Placement::Center)",
        ".aspect_ratio(",
        ".flex_wrap(::fused::prelude::Wrap::WrapReverse)",
        ".align_content(::fused::prelude::Distribution::SpaceBetween)",
        ".gap_axes(4f32,8f32)",
        ".outline_box(2f32,65280u32)",
        ".text_align(::fused::prelude::TextAlign::Center)",
        ".font_weight(700f32)",
        ".font_family(\"SegoeUI\")",
        ".line_height(::fused::prelude::LineHeight::FontSizeRelative(1.5f32))",
        ".letter_spacing(0.5f32)",
        ".text_decoration(true,true)",
        ".text_nowrap()",
        ".border_sides([",
        ".display_none()",
    ] {
        assert!(code.contains(part), "missing {part} in {code}");
    }
}

#[test]
fn text_color_alone_draws_no_border_or_outline() {
    let code = |css: &str| {
        let source = format!("<div class=\"a\"><p>x</p></div><style>{css}</style>");
        compile_source(&source).unwrap().rust.replace(' ', "")
    };
    for css in [
        "div { color: red; }",
        "div { color: red; border-color: blue; }",
        "div { border: 2px solid red; } .a { border: none; }",
        "div { border: 2px solid red; } .a { border-style: none; }",
        "div { outline-color: red; }",
        "div { outline: 2px solid red; } .a { outline: none; }",
    ] {
        let code = code(css);
        assert!(!code.contains("border"), "{css}: {code}");
        assert!(!code.contains(".outline_box("), "{css}: {code}");
    }
    // A missing border color is the text color, and a later shorthand resets
    // the color of an earlier one.
    let code = code("div { color: #0000ff; border: 1px solid red; } .a { border: 3px solid; }");
    assert!(code.contains(".bordered(3f32,255u32)"), "{code}");
}

#[test]
fn class_rules_override_tag_rules() {
    let source = r#"<div class="a"><p>x</p></div><style>
        .a { padding: 40px; gap: 6px; display: flex; border-color: #0000ff; }
        div { padding: 4px; column-gap: 2px; display: none; border-top: 1px solid red; }
    </style>"#;
    let code = compile_source(source).unwrap().rust.replace(' ', "");
    assert!(
        code.contains(".padded_sides(40f32,40f32,40f32,40f32)"),
        "{code}"
    );
    assert!(!code.contains("gap_axes"), "{code}");
    assert!(!code.contains("display_none"), "{code}");
    assert!(code.contains("Some((1f32,255u32))"), "{code}");
}

#[test]
fn input_border_and_padding_sides_are_respected() {
    let compile = |css: &str| {
        let source = format!(
            "<script>let v=state(String::new());</script><input bind:value={{v}} /><style>input {{ {css} }}</style>"
        );
        compile_source(&source).map(|output| output.rust.replace(' ', ""))
    };
    let code = compile("border: none; padding: 4px 30px;").unwrap();
    assert!(code.contains("border_width:0f32"), "{code}");
    assert!(code.contains("padding:[4f32,30f32,4f32,30f32]"), "{code}");
    let code = compile("color: red;").unwrap();
    assert!(
        code.contains("border:12106948u32,border_width:1f32"),
        "{code}"
    );
    assert!(compile("border-top: 2px solid red;").is_err());
}

#[test]
fn expanded_css_rejects_unsupported_values() {
    for (source, message) in [
        ("<p>x</p><style>p { order: 2; }</style>", "unsupported CSS"),
        (
            "<p>x</p><style>p { flex-wrap: wrap; }</style>",
            "requires a div",
        ),
        (
            "<div></div><style>div { border-top: 1px dashed red; }</style>",
            "unsupported CSS",
        ),
        (
            "<div></div><style>div { align-content: space-around; margin: bogus; }</style>",
            "unsupported CSS",
        ),
        (
            "<div><p>x</p></div><style>div { text-align: center; }</style>",
            "text properties require a text element",
        ),
        (
            "<script>let v=state(String::new());</script><input bind:value={v} /><style>input { text-align: center; }</style>",
            "text properties require a text element",
        ),
    ] {
        let error = failure(source).to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn text_areas_share_the_input_syntax() {
    let code = compile_source(
        "<script>let v=state(String::new());</script><textarea bind:value={v} placeholder=\"Notes\" disabled={v.is_empty()} /><style>textarea { width: 100%; height: 90px; border: 1px solid #112233; border-radius: 6px; } textarea:focus { outline-color: #445566; }</style>",
    )
    .unwrap();
    syn::parse_file(&code.rust).unwrap();
    assert!(code.warnings.is_empty());
    assert!(code.rust.replace(' ', "").contains("Element::textarea("));
}

#[test]
fn invalid_inputs_are_diagnostics() {
    for (source, message) in [
        ("<textarea />", "<textarea> requires bind:value"),
        (
            "<script>let a=state(String::new());</script><textarea bind:value={a}></textarea>",
            "close <textarea> with `/>`",
        ),
        (
            "<script>let a=state(String::new()); fn f() {}</script><textarea bind:value={a} onsubmit={f} />",
            "onsubmit",
        ),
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
            "<p>x</p><style>p { align-items: center; }</style>",
            "require a div",
        ),
        (
            "<p>x</p><style>p { border: 1px dashed red; }</style>",
            "unsupported CSS",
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

#[test]
fn checkboxes_and_disabled_controls_are_generated() {
    let script = "<script>let on=state(false); let busy=state(false); fn go(){} fn set(v: bool){on = v;}</script>";
    let code = compile_source(&format!(
        "{script}<div><input type=\"checkbox\" bind:checked={{on}} onchange={{go}} disabled={{busy || on}} /><input type=\"checkbox\" checked={{!on}} onchange={{set}} /><button onclick={{go}} disabled>x</button></div><style>input {{ accent-color: #010203; }} button:disabled {{ background: #040506; }}</style>"
    ))
    .unwrap();
    syn::parse_file(&code.rust).unwrap();
    assert!(code.warnings.is_empty());
    let rust = code.rust.replace(' ', "");
    for part in [
        "accent:66051u32",
        "busy.get()||on.get()",
        "!on.get()",
        "on.set(__fused_on);__fused_change();",
        "__fused_change(__fused_on);",
        ".disabled({move||true})",
        "opacity:1f32,background:::core::option::Option::Some(263430u32)",
    ] {
        assert!(rust.contains(part), "{part} in {rust}");
    }
    for (body, message) in [
        ("<input type=\"checkbox\" />", "requires bind:checked"),
        ("<input type=\"checkbox\" checked={on} />", "needs onchange"),
        ("<input type=\"checkbox\" bind:checked={nope} />", "state()"),
        (
            "<input type=\"checkbox\" bind:checked={on} bind:value={on} />",
            "a checkbox accepts",
        ),
        (
            "<input bind:value={on} checked={on} />",
            "type=\"checkbox\"",
        ),
        (
            "<input type=\"radio\" bind:checked={on} />",
            "a radio button accepts",
        ),
        (
            "<input type=\"password\" bind:value={on} />",
            "unsupported input type",
        ),
        ("<input type=\"radio\" bind:group={on} />", "needs value="),
        ("<input type=\"radio\" value={on} />", "requires bind:group"),
        ("<input type=\"radio\" checked={on} />", "needs onchange"),
        (
            "<input type=\"radio\" checked={on} onchange={set} />",
            "takes an argument",
        ),
        (
            "<input type=\"radio\" bind:group={nope} value={1} />",
            "state()",
        ),
        (
            "<input type=\"checkbox\" bind:checked={on} bind:group={on} />",
            "type=\"radio\"",
        ),
        ("<p disabled>x</p>", "button or an input"),
        (
            "<p>x</p><style>p:disabled { color: red; }</style>",
            ":disabled requires",
        ),
        (
            "<button onclick={go}>x</button><style>button:disabled { opacity: 2; }</style>",
            "unsupported CSS",
        ),
        (
            "<button onclick={go}>x</button><style>button { accent-color: red; }</style>",
            "checkbox",
        ),
    ] {
        let error = failure(&format!("{script}{body}")).to_string();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn labels_hold_text_next_to_a_control() {
    let script = "<script>let on=state(false); let n=state(1);</script>";
    let code = compile_source(&format!(
        "{script}<label><input type=\"checkbox\" bind:checked={{on}} /> Send {{n}}\n    copies {{#if on}}<p>now</p>{{/if}}</label><style>label {{ gap: 4px; padding: 2px; }}</style>"
    ))
    .unwrap();
    syn::parse_file(&code.rust).unwrap();
    assert!(code.warnings.is_empty());
    let rust = code.rust.replace(' ', "");
    assert!(code.rust.contains("\"Send {} copies\""), "{rust}");
    assert!(rust.contains("Element::row(["), "{rust}");
    assert!(rust.contains(".labelled()"), "{rust}");
    // Text outside labels still needs an element of its own.
    failure("<div>text</div>");
    failure("<label>text");
    failure("<label>x</label><style>label { overflow: hidden; }</style>");
}

#[test]
fn images_are_measured_and_included() {
    const FILE: &str = "tests/harbour.png";
    let code = compile_source(&format!(
        "<div><img src=\"{FILE}\" alt=\"Sea\" /></div><style>img {{ width: 50%; object-fit: cover; border-radius: 8px; }}</style>"
    ))
    .unwrap();
    syn::parse_file(&code.rust).unwrap();
    assert!(code.warnings.is_empty());
    assert_eq!(code.files, [std::path::PathBuf::from(FILE)]);
    let rust = code.rust.replace(' ', "");
    for part in [
        "\"tests/harbour.png\")),(6u32,4u32))",
        ".object_fit(::fused::prelude::ObjectFit::Cover).alt(\"Sea\").rounded(8f32)",
    ] {
        assert!(rust.contains(part), "{part} in {rust}");
    }
    // A photo with a rotation mark takes its upright size.
    let rotated = compile_source("<img src=\"tests/rotated.jpg\" />").unwrap();
    assert!(rotated.rust.replace(' ', "").contains("(8u32,16u32)"));
    for (source, message) in [
        ("<img />", "requires src"),
        ("<img src=\"x.png\">", "close <img>"),
        (
            "<img src=\"tests/none.png\" />",
            "cannot use image `tests/none.png`",
        ),
        (
            "<img src=\"tests/components.rs\" />",
            "only PNG, JPEG and WebP",
        ),
        ("<img src={path} />", "in quotes"),
        (
            "<p>x</p><style>p { object-fit: cover; }</style>",
            "requires an image",
        ),
    ] {
        let error = failure(source).to_string();
        assert!(error.contains(message), "{source}: {error}");
    }
    let source = "<div>\n  <img src=\"none.png\" />\n</div>";
    assert_eq!(failure(source).location(source), (2, 13));
}

#[test]
fn sliders_and_lists_are_generated() {
    let script = "<script>let v=state(0.5); let list=state(vec![String::new()]); let i=state(0); fn set(x: f32){} fn go(){}</script>";
    let code = compile_source(&format!(
        "{script}<div><input type=\"range\" min={{0.}} max={{v * 2.}} bind:value={{v}} onchange={{set}} /><select options={{list}} value={{i + 1}} onchange={{go}} disabled /></div><style>input {{ accent-color: #010203; background: #000001; }} select {{ accent-color: #010203; padding: 2px; border: 1px solid #000002; }} select:hover {{ background: #000003; }}</style>"
    ))
    .unwrap();
    syn::parse_file(&code.rust).unwrap();
    assert!(code.warnings.is_empty());
    let rust = code.rust.replace(' ', "");
    for part in [
        "[v.get(),0.,v.get()*2.,1f32]",
        "|__fused_value:f32|{v.set(__fused_value);__fused_change(__fused_value);}",
        "SliderStyle{background:1u32,accent:66051u32}",
        "move||list.get()",
        "move||i.get()+1",
        "let_=__fused_value;__fused_change();",
        "hover:3u32",
        "border:2u32",
        ".disabled({move||true})",
    ] {
        assert!(rust.contains(part), "{part} in {rust}");
    }
    for (body, message) in [
        ("<input type=\"range\" />", "a slider requires bind:value"),
        ("<input type=\"range\" value={v} />", "needs onchange"),
        (
            "<input type=\"range\" bind:value={nope} />",
            "requires a f32",
        ),
        (
            "<input type=\"range\" bind:value={v} placeholder=\"x\" />",
            "a slider accepts",
        ),
        ("<input min={0.} bind:value={v} />", "type=\"range\""),
        ("<select bind:value={i} />", "requires options"),
        ("<select options={list} />", "<select> requires bind:value"),
        (
            "<select options={list} bind:value={i}></select>",
            "with `/>`",
        ),
        (
            "<p>x</p><style>p { accent-color: red; }</style>",
            "a slider or a list",
        ),
        (
            "<input type=\"range\" bind:value={v} /><style>input:hover { background: red; }</style>",
            "a radio button or a list",
        ),
    ] {
        let error = failure(&format!("{script}{body}")).to_string();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn button_text_can_depend_on_state() {
    let code = compile_source(
        "<script>let n=state(1); fn go(){}</script><button onclick={go}>Sent {n}</button>",
    )
    .unwrap();
    syn::parse_file(&code.rust).unwrap();
    let rust = code.rust.replace(' ', "");
    assert!(
        rust.contains("Element::bound_text({letn=n.clone();move||format!(\"Sent{}\",n.get())}"),
        "{rust}"
    );
}

#[test]
fn radio_buttons_write_their_value() {
    let script = "<script>let size=state(1); let base=state(1); fn go(){} fn set(v: i32){size = v;}</script>";
    let code = compile_source(&format!(
        "{script}<div><input type=\"radio\" bind:group={{size}} value={{base + 1}} onchange={{go}} /><input type=\"radio\" checked={{size == 3}} value={{3}} onchange={{set}} /></div><style>input {{ border-radius: 2px; }}</style>"
    ))
    .unwrap();
    syn::parse_file(&code.rust).unwrap();
    assert_eq!(code.warnings.len(), 2);
    let rust = code.rust.replace(' ', "");
    for part in [
        "move||size.get()==(base.get()+1)",
        "size.set(base.get()+1);__fused_change();",
        ".radio_group(&size)",
        "move||size.get()==3",
        "__fused_change(3);",
    ] {
        assert!(rust.contains(part), "{part} in {rust}");
    }
}

#[test]
fn looks_that_an_element_cannot_have_are_diagnostics() {
    let script = "<script>let on=state(false); let v=state(1.); fn go(){}</script>";
    let button = "<button onclick={go}>x</button>";
    let slider = "<input type=\"range\" bind:value={v} />";
    for (body, style, message) in [
        (
            button,
            "button:checked { color: red; }",
            ":checked requires",
        ),
        (button, "button { transition: width 1s; }", "transition"),
        (
            button,
            "button { animation: grow 1s; }",
            "no @keyframes grow",
        ),
        (
            button,
            "button:hover { transform: rotate(2deg); }",
            "transform",
        ),
        (
            "<p>x</p>",
            "p::checkmark { color: red; }",
            "::checkmark requires",
        ),
        (
            slider,
            "input { background: linear-gradient(red, blue); }",
            "not a gradient",
        ),
        (
            slider,
            "input:disabled { transform: scale(2); }",
            "a transform in a state",
        ),
        (
            "<p>x</p>",
            "@keyframes a { from { width: 1px; } } p { animation: a 1s; }",
            "unsupported CSS in @keyframes",
        ),
        (
            "<input type=\"range\" switch bind:value={v} />",
            "",
            "switch requires",
        ),
        ("<canvas />", "", "<canvas> requires"),
        (
            "<p>x</p>",
            "p { background: conic-gradient(red, blue); }",
            "conic",
        ),
    ] {
        let source = format!("{script}{body}<style>{style}</style>");
        let error = failure(&source).to_string();
        assert!(error.contains(message), "{body} {style}: {error}");
    }
}

#[test]
fn one_rule_can_have_several_selectors() {
    let output = compile_source("<div><p class=\"a\">x</p><h1>y</h1></div><style>.a, h1 { color: #112233; } .b, p { padding: 3px; }</style>").unwrap();
    let code = output.rust.replace(' ', "");
    assert_eq!(code.matches("1122867u32").count(), 2);
    assert!(code.contains(".padded_sides(3f32,3f32,3f32,3f32)"));
    assert_eq!(output.warnings.len(), 1, "nothing has the class b");
}
