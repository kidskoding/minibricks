const KEYWORDS: &str = "all alter and as asc between by case cast catalog create cross delete desc describe \
    distinct drop else end except exists explain external false filter from full group \
    having if ilike in inner insert intersect into is join left like limit location not \
    null offset on or order outer over partition replace right schema select set show \
    stored table then true union update using values view when where window with";

/// The query as HTML, with keywords, strings, numbers and comments wrapped
/// in spans for the editor to color.
pub fn highlight(sql: &str) -> String {
    let mut html = String::with_capacity(sql.len() * 2);
    let mut rest = sql;
    while let Some(first) = rest.chars().next() {
        let (class, len) = if rest.starts_with("--") {
            (Some("comment"), rest.find('\n').unwrap_or(rest.len()))
        } else if let Some(body) = rest.strip_prefix("/*") {
            let len = body.find("*/").map_or(rest.len(), |end| end + 4);
            (Some("comment"), len)
        } else if first == '\'' {
            (Some("string"), string_len(rest))
        } else if first.is_ascii_digit() {
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                .unwrap_or(rest.len());
            (Some("number"), len)
        } else if first.is_alphabetic() || first == '_' {
            let len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let word = rest[..len].to_ascii_lowercase();
            let keyword = KEYWORDS.split_whitespace().any(|keyword| keyword == word);
            (keyword.then_some("keyword"), len)
        } else {
            (None, first.len_utf8())
        };
        let (token, after) = rest.split_at(len);
        match class {
            Some(class) => {
                html.push_str(&format!("<span class=\"{class}\">"));
                escape(token, &mut html);
                html.push_str("</span>");
            }
            None => escape(token, &mut html),
        }
        rest = after;
    }
    html
}

/// A quoted string's length, where '' is a quote inside it.
fn string_len(text: &str) -> usize {
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((index, c)) = chars.next() {
        if c == '\'' {
            if chars.peek().is_some_and(|&(_, next)| next == '\'') {
                chars.next();
            } else {
                return index + 1;
            }
        }
    }
    text.len()
}

fn escape(text: &str, html: &mut String) {
    for c in text.chars() {
        match c {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            c => html.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_keywords_strings_numbers_and_comments() {
        assert_eq!(
            highlight("select city, 'it''s' from t where n > 2.5 -- note"),
            "<span class=\"keyword\">select</span> city, \
             <span class=\"string\">'it''s'</span> \
             <span class=\"keyword\">from</span> t \
             <span class=\"keyword\">where</span> n &gt; \
             <span class=\"number\">2.5</span> \
             <span class=\"comment\">-- note</span>"
        );
    }

    #[test]
    fn leaves_names_alone() {
        assert_eq!(highlight("from_date selected t1"), "from_date selected t1");
    }

    #[test]
    fn copes_with_unfinished_text() {
        assert_eq!(highlight("'open"), "<span class=\"string\">'open</span>");
        assert_eq!(
            highlight("/* open"),
            "<span class=\"comment\">/* open</span>"
        );
        assert_eq!(highlight("é<"), "é&lt;");
    }
}
