//! Checks that compiled catalog keys still match calls in the client.

use std::collections::BTreeSet;
use std::path::Path;

use proc_macro2::{TokenStream, TokenTree};

fn add_source_keys(
    dir: &Path,
    keys: &mut BTreeSet<(String, String)>,
    single_lang: &mut BTreeSet<(String, String)>,
) {
    for entry in dir.read_dir().expect("source directory") {
        let path = entry.expect("source entry").path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "regression") {
                add_source_keys(&path, keys, single_lang);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = std::fs::read_to_string(&path).expect("Rust source");
            let tokens = source
                .parse()
                .unwrap_or_else(|e| panic!("cannot tokenize {}: {e}", path.display()));
            add_keys(tokens, keys, single_lang);
        }
    }
}

fn add_keys(
    tokens: TokenStream,
    keys: &mut BTreeSet<(String, String)>,
    single_lang: &mut BTreeSet<(String, String)>,
) {
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Group(group) => add_keys(group.stream(), keys, single_lang),
            TokenTree::Ident(name)
                if name == "tr"
                    && matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '!') =>
            {
                tokens.next();
                if let Some(TokenTree::Group(group)) = tokens.next() {
                    let args = group.stream();
                    if let Some((context, english, is_single_lang)) = catalog_key(args.clone()) {
                        if is_single_lang {
                            single_lang.insert((context.clone(), english.clone()));
                        }
                        keys.insert((context, english));
                    }
                    add_keys(args, keys, single_lang);
                }
            }
            _ => {}
        }
    }
}

fn catalog_key(args: TokenStream) -> Option<(String, String, bool)> {
    let mut args = args.into_iter();
    let (context, literal) = match args.next()? {
        TokenTree::Literal(literal) => (String::new(), literal),
        TokenTree::Ident(context) => {
            let TokenTree::Punct(separator) = args.next()? else {
                return None;
            };
            let TokenTree::Literal(literal) = args.next()? else {
                return None;
            };
            if separator.as_char() != ':' {
                return None;
            }
            (context.to_string(), literal)
        }
        _ => return None,
    };
    let english = syn::parse_str::<syn::LitStr>(&literal.to_string())
        .ok()?
        .value();
    // 3-language inline calls have `, "<ja>", "<ru>"` right after the English literal.
    let is_three_lang = match args.next() {
        Some(TokenTree::Punct(p)) if p.as_char() == ',' => match args.next() {
            Some(TokenTree::Literal(second)) => {
                syn::parse_str::<syn::LitStr>(&second.to_string()).is_ok()
                    && matches!(args.next(), Some(TokenTree::Punct(p)) if p.as_char() == ',')
                    && matches!(args.next(), Some(TokenTree::Literal(third)) if syn::parse_str::<syn::LitStr>(&third.to_string()).is_ok())
            }
            _ => false,
        },
        _ => false,
    };
    Some((context, english, !is_three_lang))
}

#[test]
fn each_catalog_key_matches_a_client_translation_call() {
    let mut keys = BTreeSet::new();
    let mut single_lang = BTreeSet::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for source in ["src", "crates/taiko-proto/src"] {
        add_source_keys(&root.join(source), &mut keys, &mut single_lang);
    }
    for lang in crate::lang::Lang::ALL {
        let missing: Vec<_> = crate::lang::entries(lang)
            .iter()
            .filter(|&&(context, english, _)| {
                !keys.contains(&(context.to_string(), english.to_string()))
            })
            .map(|&(context, english, _)| format!("{} [{context}]\t{english:?}", lang.code()))
            .collect();
        assert!(
            missing.is_empty(),
            "unused catalog keys for {}:\n{}",
            lang.code(),
            missing.join("\n")
        );
    }
}

#[test]
fn every_settings_translation_has_a_simplified_chinese_entry() {
    let mut keys = BTreeSet::new();
    let mut single_lang = BTreeSet::new();
    for source in [
        include_str!("../settings.rs"),
        include_str!("../screens/settings.rs"),
    ] {
        add_keys(source.parse().unwrap(), &mut keys, &mut single_lang);
    }
    let missing = crate::lang::with(crate::lang::Lang::ZhCn, || {
        keys.iter()
            .filter(|(context, english)| crate::lang::translation(context, english).is_none())
            .collect::<Vec<_>>()
    });
    assert!(
        missing.is_empty(),
        "missing Settings translations: {missing:#?}"
    );
}

#[test]
fn every_client_translation_has_a_simplified_chinese_entry() {
    let mut keys = BTreeSet::new();
    let mut single_lang = BTreeSet::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    add_source_keys(&root.join("src"), &mut keys, &mut single_lang);
    let missing = crate::lang::with(crate::lang::Lang::ZhCn, || {
        keys.iter()
            .filter(|(context, english)| crate::lang::translation(context, english).is_none())
            .collect::<Vec<_>>()
    });
    assert!(
        missing.is_empty(),
        "missing zh-CN client translations ({}): {missing:#?}",
        missing.len()
    );
}

#[test]
fn every_single_language_translation_has_russian_and_japanese_entries() {
    let mut keys = BTreeSet::new();
    let mut single_lang = BTreeSet::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    add_source_keys(&root.join("src"), &mut keys, &mut single_lang);
    for lang in [crate::lang::Lang::Ru, crate::lang::Lang::Ja] {
        let missing = crate::lang::with(lang, || {
            single_lang
                .iter()
                .filter(|(context, english)| crate::lang::translation(context, english).is_none())
                .collect::<Vec<_>>()
        });
        assert!(
            missing.is_empty(),
            "missing {} catalog translations ({}): {missing:#?}",
            lang.code(),
            missing.len()
        );
    }
}

#[test]
fn catalogs_translate_single_language_calls() {
    let file = "chart.osu";
    for (lang, expected_file, expected_saved) in [
        (crate::lang::Lang::Ru, "Файл", "сохранено как chart.osu"),
        (
            crate::lang::Lang::Ja,
            "ファイル",
            "chart.osu として保存しました",
        ),
        (crate::lang::Lang::ZhCn, "文件", "已另存为 chart.osu"),
        (crate::lang::Lang::El, "Αρχείο", "αποθηκεύτηκε ως chart.osu"),
    ] {
        crate::lang::with(lang, || {
            assert_eq!(tr!("File"), expected_file);
            assert_eq!(tr!("saved as {file}"; file), expected_saved);
        });
    }
}

#[test]
fn greek_is_a_language_with_a_catalog_it_can_draw() {
    assert_eq!(crate::lang::Lang::parse("el"), Some(crate::lang::Lang::El));
    assert_eq!(crate::lang::Lang::El.name(), "Ελληνικά");
    crate::lang::with(crate::lang::Lang::El, || {
        assert_eq!(
            tr!("fps cap: {}", "FPS: {}", "FPS: {}"; 120),
            "όριο fps: 120"
        );
    });
    let undrawable: BTreeSet<char> = crate::lang::entries(crate::lang::Lang::El)
        .iter()
        .flat_map(|&(_, _, greek)| greek.chars())
        .filter(|&c| !c.is_whitespace() && !crate::font::drawable(c))
        .collect();
    assert!(
        undrawable.is_empty(),
        "Greek text draws as ?: {undrawable:?}"
    );
}

#[test]
fn positional_arguments_are_used_by_the_catalog_for_legacy_calls() {
    crate::lang::with(crate::lang::Lang::ZhCn, || {
        assert_eq!(
            tr!("fps cap: {}", "FPS: {}", "FPS: {}"; 120),
            "帧率上限：120"
        );
    });
}

fn toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                use std::fmt::Write;
                write!(out, "\\u{:04x}", c as u32).unwrap();
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[test]
fn en_catalog_matches_client_translation_calls() {
    use std::collections::BTreeMap;
    use std::fmt::Write;

    let mut keys = BTreeSet::new();
    let mut single_lang = BTreeSet::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for source in ["src", "crates/taiko-proto/src"] {
        add_source_keys(&root.join(source), &mut keys, &mut single_lang);
    }

    let mut out = String::from(
        "# English source template for Weblate, generated from tr! calls in the client.\n\
         # Update with: TAIKO_BLESS=1 cargo test --locked --lib regression::language_catalog::en_catalog_matches_client_translation_calls\n\n",
    );
    let mut sections: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (ctx, en) in &keys {
        sections.entry(ctx.as_str()).or_default().push(en.as_str());
    }
    if let Some(root_keys) = sections.remove("") {
        for en in root_keys {
            let escaped = toml_string(en);
            writeln!(out, "{escaped} = {escaped}").unwrap();
        }
    }
    for (ctx, ctx_keys) in sections {
        writeln!(out, "\n[{ctx}]").unwrap();
        for en in ctx_keys {
            let escaped = toml_string(en);
            writeln!(out, "{escaped} = {escaped}").unwrap();
        }
    }

    let path = root.join("assets/lang/en.toml");
    if std::env::var_os("TAIKO_BLESS").is_some() {
        std::fs::write(&path, &out).expect("write assets/lang/en.toml");
    }
    // A Windows checkout can turn the catalog's line endings into CRLF.
    let existing = std::fs::read_to_string(&path)
        .expect("assets/lang/en.toml")
        .replace("\r\n", "\n");
    assert_eq!(
        existing, out,
        "assets/lang/en.toml is out of date; run TAIKO_BLESS=1 cargo test --locked --lib regression::language_catalog::en_catalog_matches_client_translation_calls"
    );
}
