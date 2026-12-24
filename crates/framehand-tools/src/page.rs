//! Web pages as text for the agent, with their links and pictures, and the
//! license a page names (plan/M10-AGENT.md section 5). A small reader of its
//! own: agents need the words, not the layout.

/// A page the agent can read.
#[derive(Debug, Default, PartialEq)]
pub struct Page {
    pub title: String,
    pub text: String,
    /// What each link says and where it goes, without repeats.
    pub links: Vec<(String, String)>,
    /// Pictures: their description and address.
    pub pictures: Vec<(String, String)>,
}

/// `&amp;` and friends as characters.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let found = rest
            .char_indices()
            .take(12)
            .find(|(_, c)| *c == ';')
            .and_then(|(end, _)| Some((entity(&rest[1..end])?, end + 1)));
        match found {
            Some((c, n)) => {
                out.push(c);
                rest = &rest[n..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let code = match n.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => n.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "euro" => '€',
        "pound" => '£',
        "times" => '×',
        "middot" => '·',
        "bull" => '•',
        "laquo" => '«',
        "raquo" => '»',
        "deg" => '°',
        _ => return None,
    })
}

/// One tag: its name in lower case, whether it closes, and its attributes.
struct Tag<'a> {
    name: String,
    closing: bool,
    attrs: Vec<(String, &'a str)>,
}

impl Tag<'_> {
    fn attr(&self, name: &str) -> Option<String> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| unescape(v).trim().to_string())
    }
}

enum Token<'a> {
    Text(&'a str),
    Tag(Tag<'a>),
}

/// Goes through HTML. Scripts, styles and drawings are left out, except for
/// what `application/ld+json` says, which `find_license` reads by itself.
struct Tokens<'a> {
    rest: &'a str,
}

/// Where `</name` starts, in any case.
fn end_of(s: &str, name: &str) -> usize {
    let mut from = 0;
    while let Some(i) = s[from..].find("</") {
        let at = from + i;
        let after = &s.as_bytes()[at + 2..];
        if after.len() >= name.len() && after[..name.len()].eq_ignore_ascii_case(name.as_bytes()) {
            return at;
        }
        from = at + 2;
    }
    s.len()
}

impl<'a> Tokens<'a> {
    /// A tag at the start of `rest`, which begins with `<`.
    fn tag(&mut self) -> Option<Tag<'a>> {
        let s = &self.rest[1..];
        let closing = s.starts_with('/');
        let s = s.strip_prefix('/').unwrap_or(s);
        if !s.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        let end = s
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .unwrap_or(s.len());
        let name = s[..end].to_ascii_lowercase();
        let mut s = &s[end..];
        let mut attrs = vec![];
        loop {
            s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if s.is_empty() {
                break;
            }
            if let Some(after) = s.strip_prefix('>') {
                s = after;
                break;
            }
            let end = s
                .char_indices()
                .skip(1)
                .find(|(_, c)| c.is_whitespace() || matches!(c, '=' | '>' | '/'))
                .map(|(i, _)| i)
                .unwrap_or(s.len());
            let key = s[..end].to_ascii_lowercase();
            s = s[end..].trim_start();
            let mut value = "";
            if let Some(after) = s.strip_prefix('=') {
                s = after.trim_start();
                let quote = s.chars().next().filter(|c| *c == '"' || *c == '\'');
                let (v, next) = match quote {
                    Some(q) => {
                        let body = &s[1..];
                        let end = body.find(q).unwrap_or(body.len());
                        (&body[..end], body.get(end + 1..).unwrap_or(""))
                    }
                    None => {
                        let end = s
                            .find(|c: char| c.is_whitespace() || c == '>')
                            .unwrap_or(s.len());
                        s.split_at(end)
                    }
                };
                value = v;
                s = next;
            }
            attrs.push((key, value));
        }
        self.rest = s;
        Some(Tag {
            name,
            closing,
            attrs,
        })
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            if let Some(after) = self.rest.strip_prefix("<!--") {
                self.rest = after.split_once("-->").map(|(_, r)| r).unwrap_or("");
                continue;
            }
            if self.rest.starts_with("<!") || self.rest.starts_with("<?") {
                self.rest = self.rest.split_once('>').map(|(_, r)| r).unwrap_or("");
                continue;
            }
            if self.rest.starts_with('<') {
                if let Some(t) = self.tag() {
                    let skip = ["script", "style", "noscript", "template", "svg", "iframe"];
                    if !t.closing && skip.contains(&t.name.as_str()) {
                        self.rest = &self.rest[end_of(self.rest, &t.name)..];
                    }
                    return Some(Token::Tag(t));
                }
            }
            // Text up to the next tag; a lone "<" is text too.
            let end = self
                .rest
                .char_indices()
                .skip(1)
                .find(|(_, c)| *c == '<')
                .map(|(i, _)| i)
                .unwrap_or(self.rest.len());
            let (text, rest) = self.rest.split_at(end);
            self.rest = rest;
            return Some(Token::Text(text));
        }
    }
}

/// Tags that start a new line.
fn block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "br"
            | "li"
            | "ul"
            | "ol"
            | "tr"
            | "table"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "nav"
            | "main"
            | "aside"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "form"
            | "figure"
            | "figcaption"
            | "dt"
            | "dd"
            | "hr"
            | "button"
            | "option"
    )
}

/// Add words with single spaces between them.
fn push_words(out: &mut String, text: &str) {
    let text = unescape(text);
    if text.starts_with(char::is_whitespace) && !out.ends_with(char::is_whitespace) {
        out.push(' ');
    }
    let mut first = true;
    for w in text.split_whitespace() {
        if !first {
            out.push(' ');
        }
        out.push_str(w);
        first = false;
    }
    if !first && text.ends_with(char::is_whitespace) {
        out.push(' ');
    }
}

/// Read a page that came from `address`.
pub fn read(html: &str, address: &str) -> Page {
    let mut page = Page::default();
    let mut text = String::new();
    let mut in_title = false;
    let mut link: Option<(String, usize)> = None;
    for t in (Tokens { rest: html }) {
        match t {
            Token::Text(s) if in_title => push_words(&mut page.title, s),
            Token::Text(s) => push_words(&mut text, s),
            Token::Tag(t) => {
                if t.name == "title" {
                    in_title = !t.closing && page.title.is_empty();
                    continue;
                }
                if block(&t.name) && !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                match (t.name.as_str(), t.closing) {
                    ("li", false) => text.push_str("- "),
                    ("h1" | "h2" | "h3" | "h4", false) => text.push_str("# "),
                    ("td" | "th", true) => text.push_str(" | "),
                    ("a", false) => {
                        link = t
                            .attr("href")
                            .and_then(|h| join(address, &h))
                            .map(|h| (h, text.len()));
                    }
                    ("a", true) => {
                        if let Some((href, at)) = link.take() {
                            let says = text.get(at..).unwrap_or("").split_whitespace();
                            let says = says.collect::<Vec<_>>().join(" ");
                            if !page.links.iter().any(|(_, h)| *h == href) {
                                page.links.push((says, href));
                            }
                        }
                    }
                    ("img", _) => {
                        let src = t.attr("src").and_then(|h| join(address, &h));
                        if let Some(src) = src {
                            if !page.pictures.iter().any(|(_, h)| *h == src) {
                                let alt = t.attr("alt").unwrap_or_default();
                                page.pictures.push((alt, src));
                            }
                        }
                    }
                    ("meta", _) => {
                        let what = t.attr("property").or_else(|| t.attr("name"));
                        let says = t.attr("content").unwrap_or_default();
                        match what.as_deref() {
                            Some("description") if !says.is_empty() => {
                                text.push_str(&says);
                                text.push('\n');
                            }
                            Some("og:image") => {
                                if let Some(src) = join(address, &says) {
                                    page.pictures.push(("the page's own picture".into(), src));
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    page.title = page.title.trim().to_string();
    // No empty lines or list marks without words.
    page.text = text
        .lines()
        .map(str::trim)
        .filter(|l| !matches!(*l, "" | "-" | "#" | "|"))
        .collect::<Vec<_>>()
        .join("\n");
    page
}

/// Scheme and host, then the path without its query.
fn split(address: &str) -> Option<(&str, &str)> {
    let start = address.find("://")? + 3;
    let rest = &address[start..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let path = &rest[host_end..];
    let path = &path[..path.find(['?', '#']).unwrap_or(path.len())];
    Some((&address[..start + host_end], path))
}

/// The host of an address, in lower case.
pub fn host(address: &str) -> String {
    split(address)
        .map(|(site, _)| site.rsplit("//").next().unwrap_or_default())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Where a link on a page leads. Only web addresses.
pub fn join(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    let href = href.split('#').next().unwrap_or_default();
    if href.is_empty() {
        return None;
    }
    if href.starts_with("https://") || href.starts_with("http://") {
        return Some(href.to_string());
    }
    let (site, path) = split(base)?;
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{}://{rest}", base.split("://").next()?));
    }
    // "mailto:", "javascript:", "data:".
    if href
        .split(['/', '?'])
        .next()
        .is_some_and(|p| p.contains(':'))
    {
        return None;
    }
    if href.starts_with('?') {
        return Some(format!("{site}{path}{href}"));
    }
    let (to, query) = match href.find('?') {
        Some(i) => href.split_at(i),
        None => (href, ""),
    };
    let mut parts: Vec<&str> = if to.starts_with('/') {
        vec![]
    } else {
        let mut p: Vec<&str> = path.split('/').skip(1).collect();
        p.pop();
        p
    };
    let to = to.strip_prefix('/').unwrap_or(to);
    for p in to.split('/') {
        match p {
            "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    Some(format!("{site}/{}{query}", parts.join("/")))
}

/// "CC BY-SA 4.0" from a Creative Commons address.
fn creative_commons(address: &str) -> Option<String> {
    let i = address.find("creativecommons.org/")?;
    let mut p = address[i..].split('/').skip(1);
    let (kind, code) = (p.next()?, p.next()?);
    let version = p
        .next()
        .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or_default();
    let name = match (kind, code) {
        ("licenses", c) => format!("CC {}", c.to_ascii_uppercase()),
        ("publicdomain", "zero") => "CC0".into(),
        ("publicdomain", "mark") => return Some("Public domain".into()),
        _ => return None,
    };
    Some(format!("{name} {version}").trim().to_string())
}

/// The license a page names for what's on it, if any. It's shown to the user
/// as found, never taken as proof.
pub fn find_license(html: &str, address: &str) -> Option<String> {
    let mut linked = None;
    for t in (Tokens { rest: html }) {
        let Token::Tag(t) = t else { continue };
        let Some(href) = t.attr("href") else { continue };
        if let Some(cc) = creative_commons(&href) {
            return Some(cc);
        }
        let rel = t.attr("rel").unwrap_or_default().to_ascii_lowercase();
        if linked.is_none() && rel.split_whitespace().any(|r| r == "license") {
            linked = join(address, &href);
        }
    }
    // Data for search engines: "license": "https://...".
    if let Some(i) = html.find("\"license\"") {
        let after = html[i + 9..].trim_start().strip_prefix(':');
        let value = after
            .and_then(|a| a.trim_start().strip_prefix('"'))
            .and_then(|a| a.split('"').next())
            .map(|v| v.replace("\\/", "/"));
        if let Some(v) = value.filter(|v| !v.is_empty() && v.len() < 200) {
            return Some(creative_commons(&v).unwrap_or(v));
        }
    }
    if linked.is_some() {
        return linked;
    }
    let host = host(address);
    let site = |s: &str| host == s || host.ends_with(&format!(".{s}"));
    [
        ("unsplash.com", "Unsplash License"),
        ("pexels.com", "Pexels License"),
        ("pixabay.com", "Pixabay Content License"),
    ]
    .iter()
    .find(|(s, _)| site(s))
    .map(|(_, l)| l.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: &str = r#"<!doctype html><html><head><title>Form&shy;Synced &amp; you</title>
<meta name="description" content="Fill forms once."><meta property="og:image" content="/og.png">
<style>p{color:red}</style><script>var a = "<p>no</p>";</script></head>
<body><nav><a href="/pricing">Pricing</a><a href="mailto:x@y.z">Mail</a></nav>
<h1>One   click</h1><p>Type it <b>once</b>,<br>never again.</p><!-- hidden -->
<ul><li>Fast</li><li><a href='docs/a.html#top'>Docs</a></li></ul>
<img src="img/logo.png" alt="Logo"><svg><text>no</text></svg><p>5 < 6</p></body></html>"#;

    #[test]
    fn a_page_becomes_text() {
        let p = read(HTML, "https://formsynced.com/start/index.html");
        assert_eq!(p.title, "Form&shy;Synced & you");
        assert_eq!(
            p.text,
            "Fill forms once.\nPricingMail\n# One click\nType it once,\nnever again.\n- Fast\n- Docs\n5 < 6"
        );
        assert_eq!(
            p.links,
            [
                (
                    "Pricing".to_string(),
                    "https://formsynced.com/pricing".to_string()
                ),
                (
                    "Docs".to_string(),
                    "https://formsynced.com/start/docs/a.html".to_string()
                )
            ]
        );
        assert_eq!(p.pictures[1].0, "Logo");
        assert_eq!(p.pictures[1].1, "https://formsynced.com/start/img/logo.png");
    }

    #[test]
    fn broken_pages_dont_break_it() {
        for h in [
            "<",
            "<a",
            "<a href=",
            "<a href='x",
            "<!--",
            "</",
            "<p",
            "<é>",
            "&",
            "&#xfffffff;",
            "<script>",
            "a<b",
            "<a =>x",
            "&é;",
        ] {
            read(h, "https://a.b/");
            find_license(h, "https://a.b/");
        }
    }

    #[test]
    fn links_are_joined() {
        let j = |h| join("https://a.b/x/y?q=1", h).unwrap_or_default();
        assert_eq!(j("z"), "https://a.b/x/z");
        assert_eq!(j("../z?k=2#f"), "https://a.b/z?k=2");
        assert_eq!(j("//c.d/e"), "https://c.d/e");
        assert_eq!(j("?p=2"), "https://a.b/x/y?p=2");
        assert_eq!(j("javascript:alert(1)"), "");
        assert_eq!(join("https://a.b", "c").as_deref(), Some("https://a.b/c"));
        assert_eq!(host("https://WWW.A.b/x"), "www.a.b");
    }

    #[test]
    fn licenses_are_found() {
        let l = |h: &str, a: &str| find_license(h, a);
        assert_eq!(
            l(
                r#"<a rel="license" href="https://creativecommons.org/licenses/by-sa/4.0/">x</a>"#,
                "https://a.b/"
            )
            .as_deref(),
            Some("CC BY-SA 4.0")
        );
        assert_eq!(
            l(
                r#"<script type="application/ld+json">{"license": "https:\/\/creativecommons.org\/publicdomain\/zero\/1.0\/"}</script>"#,
                "https://a.b/"
            )
            .as_deref(),
            Some("CC0 1.0")
        );
        assert_eq!(
            l("<link rel=license href=/terms>", "https://a.b/x").as_deref(),
            Some("https://a.b/terms")
        );
        assert_eq!(
            l("<p>x</p>", "https://www.pexels.com/photo/1").as_deref(),
            Some("Pexels License")
        );
        assert_eq!(l("<p>x</p>", "https://notpexels.com/"), None);
    }
}
