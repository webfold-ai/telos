//! Exercise the actual SWC lexer path that uses the patched string buffer.
use swc_common::{sync::Lrc, FileName, SourceMap};
use swc_ecma_ast::{
    Decl, EsVersion, Expr, JSXAttrOrSpread, JSXAttrValue, JSXElementChild, ModuleItem, Stmt,
};
use swc_ecma_parser::{lexer::Lexer, EsSyntax, Parser, StringInput, Syntax};

#[test]
fn entity_buffer_supports_numeric_slicing_and_unicode_formatting() {
    use smartstring::{LazyCompact, SmartString};
    let mut numeric = SmartString::<LazyCompact>::default();
    for character in "#x1F642".chars() {
        numeric.push(character);
    }
    assert_eq!(
        char::from_u32(u32::from_str_radix(&numeric[2..], 16).unwrap()),
        Some('🙂')
    );
    assert_eq!(format!("&{numeric};"), "&#x1F642;");

    let mut unicode = SmartString::<LazyCompact>::default();
    unicode.push('é');
    unicode.push('🙂');
    assert_eq!(&unicode[..2], "é");
    assert_eq!(&unicode[2..], "🙂");
    assert_eq!(format!("{unicode}"), "é🙂");
}

fn decoded_jsx(source: &str) -> (String, String) {
    let map: Lrc<SourceMap> = Default::default();
    let file = map.new_source_file(
        FileName::Custom("synthetic.jsx".into()).into(),
        source.to_owned(),
    );
    let lexer = Lexer::new(
        Syntax::Es(EsSyntax {
            jsx: true,
            ..Default::default()
        }),
        EsVersion::EsNext,
        StringInput::from(&*file),
        None,
    );
    let mut parser = Parser::new_from(lexer);
    let module = parser.parse_module().expect("synthetic JSX must parse");
    assert!(parser.take_errors().is_empty());
    let ModuleItem::Stmt(Stmt::Decl(Decl::Var(declaration))) = &module.body[0] else {
        panic!("expected the synthetic variable declaration");
    };
    let Expr::JSXElement(element) = &**declaration.decls[0].init.as_ref().expect("JSX initializer")
    else {
        panic!("expected the synthetic JSX element");
    };
    let JSXAttrOrSpread::JSXAttr(attribute) = &element.opening.attrs[0] else {
        panic!("expected the synthetic JSX attribute");
    };
    let Some(JSXAttrValue::Str(value)) = &attribute.value else {
        panic!("expected the decoded JSX string attribute");
    };
    let text = element
        .children
        .iter()
        .map(|child| match child {
            JSXElementChild::JSXText(text) => text.value.to_string(),
            _ => panic!("expected only synthetic JSX text"),
        })
        .collect();
    (value.value.to_string_lossy().into_owned(), text)
}

#[test]
fn swc_decodes_named_and_numeric_entities_with_multibyte_text() {
    let (attribute, text) = decoded_jsx(r#"const view = <div title="&amp;&#x1F642;é">é🙂</div>;"#);
    assert_eq!(attribute, "&🙂é");
    assert_eq!(text, "é🙂");
}

#[test]
fn swc_preserves_named_quotes_and_decimal_entities() {
    let (attribute, text) =
        decoded_jsx(r#"const view = <div title="&#65;&#x42; &amp;&lt;&gt;&quot;&apos;">AB</div>;"#);
    assert_eq!(attribute, "AB &<>\"'");
    assert_eq!(text, "AB");
}
