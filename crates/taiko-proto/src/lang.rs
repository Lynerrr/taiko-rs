//! The interface's language: English, Japanese, Russian, Simplified Chinese or Greek (Settings >
//! System > Language).
//! Text is translated where it's written: `tr!("Play", "プレイ", "Играть")` picks one for the
//! current language, and with format arguments after a `;` (`tr!("{} maps", "{}譜面",
//! "{} карт"; n)`, or `tr!("{n} maps", "{n}譜面", "{n} карт";)` for captured variables) it formats
//! it like `format!`. Plain `"..."` text stays English.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Ja,
    Ru,
    ZhCn,
    El,
}

impl Lang {
    pub const ALL: [Lang; 5] = [Lang::En, Lang::Ja, Lang::Ru, Lang::ZhCn, Lang::El];

    /// Its own name for itself, so anyone can find theirs.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ja => "日本語",
            Lang::Ru => "Русский",
            Lang::ZhCn => "简体中文",
            Lang::El => "Ελληνικά",
        }
    }

    /// Its name in the config file.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ja => "ja",
            Lang::Ru => "ru",
            Lang::ZhCn => "zh-CN",
            Lang::El => "el",
        }
    }

    pub fn parse(s: &str) -> Option<Lang> {
        Lang::ALL
            .into_iter()
            .find(|l| l.code().eq_ignore_ascii_case(s.trim()))
    }

    /// The language `dir` steps away (wrapping).
    pub fn step(self, dir: i32) -> Lang {
        let i = Lang::ALL.iter().position(|&l| l == self).unwrap_or(0) as i32;
        Lang::ALL[(i + dir).rem_euclid(Lang::ALL.len() as i32) as usize]
    }
}

// The render thread draws what the main thread set; tests each draw in their own language.
#[cfg(not(any(test, feature = "testing")))]
static CURRENT: AtomicU8 = AtomicU8::new(0);
#[cfg(any(test, feature = "testing"))]
thread_local! {
    static CURRENT: AtomicU8 = const { AtomicU8::new(0) };
}

thread_local! {
    /// The language `with` is running in.
    static BORROWED: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with the text it asks for in `lang`, on this thread only, whatever the interface is
/// showing meanwhile.
pub fn with<T>(lang: Lang, f: impl Fn() -> T) -> T {
    struct Restore(Option<Lang>);

    impl Drop for Restore {
        fn drop(&mut self) {
            BORROWED.with(|language| language.set(self.0));
        }
    }

    let _restore = Restore(BORROWED.with(|language| language.replace(Some(lang))));
    f()
}

pub fn current() -> Lang {
    if let Some(lang) = BORROWED.with(std::cell::Cell::get) {
        return lang;
    }
    #[cfg(not(any(test, feature = "testing")))]
    let i = CURRENT.load(Ordering::Relaxed);
    #[cfg(any(test, feature = "testing"))]
    let i = CURRENT.with(|c| c.load(Ordering::Relaxed));
    Lang::ALL[i as usize % Lang::ALL.len()]
}

pub fn set(lang: Lang) {
    let i = Lang::ALL.iter().position(|&l| l == lang).unwrap_or(0) as u8;
    #[cfg(not(any(test, feature = "testing")))]
    CURRENT.store(i, Ordering::Relaxed);
    #[cfg(any(test, feature = "testing"))]
    CURRENT.with(|c| c.store(i, Ordering::Relaxed));
}

/// Russian's form of a word for `n` of it: one (1, 21, 31...), few (2-4, 22-24...) or many
/// (0, 5-20, 25-30...): `ru_plural(n, ["карта", "карты", "карт"])`.
pub fn ru_plural<N: TryInto<u64>>(n: N, [one, few, many]: [&'static str; 3]) -> &'static str {
    let n: u64 = n.try_into().unwrap_or(0);
    match (n % 10, n % 100) {
        (1, r) if r != 11 => one,
        (2..=4, r) if !(12..=14).contains(&r) => few,
        _ => many,
    }
}

/// Has a `{` or `}`: text for `format!`, which the plain `tr!` would show as it is.
pub const fn has_brace(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{' || b[i] == b'}' {
            return true;
        }
        i += 1;
    }
    false
}

pub type Entry = (&'static str, &'static str, &'static str);

// The client enables the catalog. The server uses the inline strings.
mod tables {
    #[cfg(feature = "client-catalog")]
    include!(concat!(env!("OUT_DIR"), "/lang_tables.rs"));
    #[cfg(not(feature = "client-catalog"))]
    pub static JA: &[super::Entry] = &[];
    #[cfg(not(feature = "client-catalog"))]
    pub static RU: &[super::Entry] = &[];
    #[cfg(not(feature = "client-catalog"))]
    pub static ZH_CN: &[super::Entry] = &[];
    #[cfg(not(feature = "client-catalog"))]
    pub static EL: &[super::Entry] = &[];
}

/// Every translation `lang` has.
pub fn entries(lang: Lang) -> &'static [Entry] {
    match lang {
        Lang::En => &[],
        Lang::Ja => tables::JA,
        Lang::Ru => tables::RU,
        Lang::ZhCn => tables::ZH_CN,
        Lang::El => tables::EL,
    }
}

/// The current language's words for `en` (in `ctx`, "" for none), if it has them.
pub fn translation(ctx: &str, en: &str) -> Option<&'static str> {
    let table = entries(current());
    table
        .binary_search_by(|e| (e.0, e.1).cmp(&(ctx, en)))
        .ok()
        .map(|i| table[i].2)
}

/// `en` in the current language: what `tr!` without arguments gives.
pub fn text(ctx: &str, en: &'static str) -> &'static str {
    translation(ctx, en).unwrap_or(en)
}

/// How many forms a word takes for a count in `lang`, in the order `plural` picks them.
#[cfg(test)]
pub fn plural_forms(lang: Lang) -> usize {
    match lang {
        Lang::En | Lang::El => 2,
        Lang::Ja | Lang::ZhCn => 1,
        Lang::Ru => 3,
    }
}

/// Which of `lang`'s forms a word takes for `n` of it: English and Greek one / other; Russian one (1, 21,
/// 31...), few (2-4, 22-24..., and fractions) or many (0, 5-20, 25-30...).
pub fn plural(lang: Lang, n: f64) -> usize {
    let whole = n.fract() == 0.0;
    match lang {
        Lang::Ja | Lang::ZhCn => 0,
        Lang::En | Lang::El => usize::from(n != 1.0),
        Lang::Ru if !whole => 1,
        Lang::Ru => {
            let n = n.abs() as u64;
            match (n % 10, n % 100) {
                (1, r) if r != 11 => 0,
                (2..=4, r) if !(12..=14).contains(&r) => 1,
                _ => 2,
            }
        }
    }
}

/// One `{...}` in a text: what it shows and how.
struct Hole<'a> {
    /// A position (`{}` counts on, `{0}` says which) or a name.
    arg: Arg<'a>,
    /// What follows a `:` (`+.0`), empty if nothing does.
    spec: &'a str,
    /// The word forms after `|`s, to pick from by the argument's count.
    forms: Option<&'a str>,
}

#[derive(PartialEq)]
enum Arg<'a> {
    Pos(usize),
    Name(&'a str),
}

/// Each piece of `text`: plain text (with `{{` / `}}` made single), or a hole. `None` if a brace
/// isn't closed.
fn pieces(text: &str) -> Option<Vec<Result<std::borrow::Cow<'_, str>, Hole<'_>>>> {
    let mut out = Vec::new();
    let mut next = 0;
    let mut rest = text;
    while !rest.is_empty() {
        let stop = rest.find(['{', '}']).unwrap_or(rest.len());
        if stop > 0 {
            out.push(Ok(rest[..stop].into()));
        }
        rest = &rest[stop..];
        if let Some(r) = rest.strip_prefix("{{").or_else(|| rest.strip_prefix("}}")) {
            out.push(Ok(rest[..1].to_string().into()));
            rest = r;
        } else if let Some(r) = rest.strip_prefix('{') {
            let end = r.find('}')?;
            let inside = &r[..end];
            let (head, forms) = match inside.split_once('|') {
                Some((h, f)) => (h, Some(f)),
                None => (inside, None),
            };
            let (name, spec) = head.split_once(':').unwrap_or((head, ""));
            let arg = if name.is_empty() {
                next += 1;
                Arg::Pos(next - 1)
            } else if let Ok(i) = name.parse() {
                Arg::Pos(i)
            } else {
                Arg::Name(name)
            };
            out.push(Err(Hole { arg, spec, forms }));
            rest = &r[end + 1..];
        } else if !rest.is_empty() {
            return None;
        }
    }
    Some(out)
}

/// `v` written the way `spec` says, for the specs the texts use (anything else writes it plainly).
fn write_spec(out: &mut String, v: &dyn std::fmt::Display, spec: &str) {
    use std::fmt::Write;
    let _ = match spec {
        ".0" => write!(out, "{v:.0}"),
        ".1" => write!(out, "{v:.1}"),
        ".2" => write!(out, "{v:.2}"),
        ".3" => write!(out, "{v:.3}"),
        "+.0" => write!(out, "{v:+.0}"),
        "+.1" => write!(out, "{v:+.1}"),
        "+.2" => write!(out, "{v:+.2}"),
        "02" => write!(out, "{v:02}"),
        "03" => write!(out, "{v:03}"),
        _ => write!(out, "{v}"),
    };
}

/// The specs `write_spec` knows.
pub const SPECS: [&str; 10] = ["", ".0", ".1", ".2", ".3", "+.0", "+.1", "+.2", "02", "03"];

/// A translation `t` of the English `en` filled in with the arguments `tr!` was given: a hole
/// takes its spec from the English hole for the same argument unless it has its own, and
/// `{n|form|form}` picks a form by `n`'s count. A hole with no argument stays as written.
pub fn fill(
    t: &str,
    en: &str,
    pos: &[&dyn std::fmt::Display],
    named: &[(&str, &dyn std::fmt::Display)],
) -> String {
    let Some(parts) = pieces(t) else {
        return t.to_string();
    };
    let en_holes = pieces(en).unwrap_or_default();
    let en_spec = |arg: &Arg| {
        en_holes.iter().find_map(|p| match p {
            Err(h) if h.arg == *arg => Some(h.spec),
            _ => None,
        })
    };
    let lang = current();
    let mut out = String::with_capacity(t.len() + 16);
    for part in &parts {
        let h = match part {
            Ok(s) => {
                out.push_str(s);
                continue;
            }
            Err(h) => h,
        };
        let value = match h.arg {
            Arg::Pos(i) => pos.get(i).copied(),
            Arg::Name(n) => named.iter().find(|a| a.0 == n).map(|a| a.1),
        };
        let Some(v) = value else {
            out.push('{');
            out.push_str(match h.arg {
                Arg::Pos(_) => "",
                Arg::Name(n) => n,
            });
            out.push('}');
            continue;
        };
        if let Some(forms) = h.forms {
            let n: f64 = v.to_string().trim().parse().unwrap_or(0.0);
            let forms: Vec<&str> = forms.split('|').collect();
            out.push_str(forms[plural(lang, n).min(forms.len() - 1)]);
        } else {
            let spec = if h.spec.is_empty() {
                en_spec(&h.arg).unwrap_or("")
            } else {
                h.spec
            };
            write_spec(&mut out, v, spec);
        }
    }
    out
}

/// Whether `a[from..to]` is `b`, in a `const`.
const fn same(a: &[u8], from: usize, to: usize, b: &str) -> bool {
    let b = b.as_bytes();
    if to - from != b.len() {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        if a[from + i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// What's wrong with the holes of `en`, a `tr!` text given the variables `vars`: 0 nothing, 1 a
/// `{name}` that isn't among `vars` (a translation couldn't show it), 2 a spec `write_spec`
/// doesn't know (a translation would write it plainly).
pub const fn hole_trouble(en: &str, vars: &[&str]) -> u8 {
    let b = en.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'{' {
            i += 1;
            continue;
        }
        if i + 1 < b.len() && b[i + 1] == b'{' {
            i += 2;
            continue;
        }
        let start = i + 1;
        let mut colon = start;
        while colon < b.len() && b[colon] != b'}' && b[colon] != b':' {
            colon += 1;
        }
        if colon > start && !b[start].is_ascii_digit() {
            let mut k = 0;
            let mut found = false;
            while k < vars.len() {
                found |= same(b, start, colon, vars[k]);
                k += 1;
            }
            if !found {
                return 1;
            }
        }
        let mut end = colon;
        while end < b.len() && b[end] != b'}' {
            end += 1;
        }
        if colon < end {
            let mut k = 0;
            let mut known = false;
            while k < SPECS.len() {
                known |= same(b, colon + 1, end, SPECS[k]);
                k += 1;
            }
            if !known {
                return 2;
            }
        }
        i = end + 1;
    }
    0
}

/// Text in the current language: `tr!(english, japanese, russian)`, or with `format!`
/// arguments after a `;` (each translation must use them all; just `;` formats in captured
/// variables).
#[macro_export]
macro_rules! tr {
    ($en:literal, $ja:literal, $ru:literal $(,)?) => {{
        const {
            assert!(
                !($crate::lang::has_brace($en) || $crate::lang::has_brace($ja) || $crate::lang::has_brace($ru)),
                "tr! text with braces needs a ; after it to be formatted"
            )
        };
        match $crate::lang::current() {
            $crate::lang::Lang::En => $en,
            $crate::lang::Lang::Ja => $ja,
            $crate::lang::Lang::Ru => $ru,
            $crate::lang::Lang::ZhCn | $crate::lang::Lang::El => $crate::lang::text("", $en),
        }
    }};
    ($en:literal, $ja:literal, $ru:literal; [$($arg:expr),* $(,)?] [$($var:ident),* $(,)?]) => {
        match $crate::lang::current() {
            $crate::lang::Lang::En => format!($en $(, $arg)*),
            $crate::lang::Lang::Ja => format!($ja $(, $arg)*),
            $crate::lang::Lang::Ru => format!($ru $(, $arg)*),
            $crate::lang::Lang::ZhCn | $crate::lang::Lang::El => $crate::tr!(@catalog $en [$($arg),*] [$($var),*]),
        }
    };
    (@catalog $en:literal [$($arg:expr),* $(,)?] [$($var:ident),* $(,)?]) => {{
        const {
            assert!($crate::lang::hole_trouble($en, &[$(stringify!($var)),*]) == 0);
        }
        match $crate::lang::translation("", $en) {
            None => format!($en $(, $arg)*),
            Some(t) => $crate::lang::fill(
                t,
                $en,
                &[$(&$arg as &dyn ::std::fmt::Display),*],
                &[$((stringify!($var), &$var as &dyn ::std::fmt::Display)),*],
            ),
        }
    }};
    ($en:literal, $ja:literal, $ru:literal; $($arg:expr),* $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Lang::En => format!($en $(, $arg)*),
            $crate::lang::Lang::Ja => format!($ja $(, $arg)*),
            $crate::lang::Lang::Ru => format!($ru $(, $arg)*),
            $crate::lang::Lang::ZhCn | $crate::lang::Lang::El => {
                // Legacy calls can supply positional arguments. Captured names need the
                // explicit argument list above so the catalog can format them.
                match $crate::lang::translation("", $en)
                    .filter(|_| $crate::lang::hole_trouble($en, &[]) == 0)
                {
                    Some(t) => $crate::lang::fill(t, $en, &[$(&$arg as &dyn ::std::fmt::Display),*], &[]),
                    None => format!($en $(, $arg)*),
                }
            }
        }
    };
    ($($ctx:ident :)? $en:literal $(,)?) => {{
        const {
            assert!(
                !$crate::lang::has_brace($en),
                "tr! text with braces needs its arguments: tr!(\"{{}} maps\", n) or tr!(\"{{n}} maps\"; n)"
            )
        };
        $crate::lang::text(concat!($(stringify!($ctx))?), $en)
    }};
    ($($ctx:ident :)? $en:literal $(, $arg:expr)* $(,)? $(; $($var:ident),* $(,)?)?) => {{
        const {
            let vars: &[&str] = &[$($(stringify!($var)),*)?];
            assert!(
                $crate::lang::hole_trouble($en, vars) != 1,
                "tr!: each {{name}} in the text goes after a ; so translations get it: tr!(\"{{n}} maps\"; n)"
            );
            assert!(
                $crate::lang::hole_trouble($en, vars) != 2,
                "tr!: a format spec lang::write_spec doesn't know"
            );
        };
        match $crate::lang::translation(concat!($(stringify!($ctx))?), $en) {
            None => format!($en $(, $arg)*),
            Some(t) => $crate::lang::fill(
                t,
                $en,
                &[$(&$arg as &dyn ::std::fmt::Display),*],
                &[$($((stringify!($var), &$var as &dyn ::std::fmt::Display)),*)?],
            ),
        }
    }};
}

/// The server answered something that makes no sense where it was asked.
pub fn odd_reply() -> String {
    tr!(
        "odd reply from the server",
        "サーバーからの応答がおかしい",
        "странный ответ сервера"
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_translation_restores_the_outer_language() {
        set(Lang::En);
        with(Lang::Ja, || {
            with(Lang::Ru, || assert_eq!(current(), Lang::Ru));
            assert_eq!(current(), Lang::Ja);
        });
        assert_eq!(current(), Lang::En);
    }

    #[test]
    fn a_panicking_translation_restores_the_previous_language() {
        set(Lang::En);
        let result = std::panic::catch_unwind(|| with(Lang::Ru, || panic!("test panic")));
        assert!(result.is_err());
        assert_eq!(current(), Lang::En);
    }

    #[test]
    fn picks_the_current_language() {
        set(Lang::Ja);
        assert_eq!(tr!("Play", "プレイ", "Играть"), "プレイ");
        // A word only one language needs is captured, not passed (format! wants every argument
        // used).
        let n = 3;
        let maps = ru_plural(n, ["карта", "карты", "карт"]);
        set(Lang::Ru);
        assert_eq!(tr!("{n} maps", "{n}譜面", "{n} {maps}";), "3 карты");
        set(Lang::En);
        assert_eq!(tr!("{} maps", "{}譜面", "{} карт"; 5), "5 maps");
        assert_eq!(Lang::parse("JA"), Some(Lang::Ja));
        assert_eq!(Lang::En.step(-1), Lang::El);
        assert_eq!(Lang::ZhCn.step(1), Lang::El);
    }

    #[test]
    fn russian_plurals() {
        let f = |n| ru_plural(n, ["карта", "карты", "карт"]);
        assert_eq!(
            [
                f(1),
                f(2),
                f(5),
                f(11),
                f(12),
                f(21),
                f(22),
                f(25),
                f(111),
                f(0)
            ],
            [
                "карта",
                "карты",
                "карт",
                "карт",
                "карт",
                "карта",
                "карты",
                "карт",
                "карт",
                "карт"
            ]
        );
    }
    /// Every translation reads: its braces close, it only asks for arguments its English has
    /// (or its counts), with specs `write_spec` knows, and its word forms fit its language.
    #[test]
    fn translations_fit_their_english() {
        for lang in Lang::ALL {
            let table = entries(lang);
            assert!(
                table
                    .windows(2)
                    .all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1))
            );
            for &(ctx, en, t) in table {
                let at = format!("{} [{ctx}] {en:?} = {t:?}", lang.code());
                let en_parts = pieces(en).unwrap_or_else(|| panic!("{at}: English braces"));
                let en_args: Vec<&Arg> = en_parts
                    .iter()
                    .filter_map(|p| p.as_ref().err().map(|h| &h.arg))
                    .collect();
                let parts = pieces(t).unwrap_or_else(|| panic!("{at}: a brace isn't closed"));
                for h in parts.iter().filter_map(|p| p.as_ref().err()) {
                    assert!(
                        en_args.contains(&&h.arg),
                        "{at}: no such argument in the English"
                    );
                    assert!(SPECS.contains(&h.spec), "{at}: unknown spec {:?}", h.spec);
                    if let Some(forms) = h.forms {
                        let n = forms.split('|').count();
                        assert_eq!(n, plural_forms(lang), "{at}: {n} word forms");
                    }
                }
                if en_args.is_empty() {
                    assert!(!has_brace(t), "{at}: braces in a text with no arguments");
                }
            }
        }
    }
}
