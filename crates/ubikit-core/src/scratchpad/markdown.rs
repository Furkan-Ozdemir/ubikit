// SPDX-License-Identifier: GPL-3.0-or-later
//! Line-based Markdown preview (spec §10.3, D19: no external crate). Positions are Unicode scalar counts.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Style {
    Bold,
    Italic,
    Strike,
    Code,
    Link(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        inline: Inline,
    },
    Item {
        ordered: Option<u32>,
        depth: u8,
        inline: Inline,
    },
    Quote {
        inline: Inline,
    },
    Code {
        text: String,
    },
    Rule,
    Paragraph {
        inline: Inline,
    },
    Blank,
}

/// One block per line; a fenced code block (```` ``` ````, open to the end if never closed) is one `Code` block.
pub fn render(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let is_fence = |l: &str| l.trim_start().starts_with("```");
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if is_fence(lines[i]) {
            let body = i + 1;
            let close = (body..lines.len())
                .find(|&j| is_fence(lines[j]))
                .unwrap_or(lines.len());
            blocks.push(Block::Code {
                text: lines[body.min(close)..close].join("\n"),
            });
            i = close + 1;
        } else {
            blocks.push(line_block(lines[i]));
            i += 1;
        }
    }
    blocks
}

/// Deepest list level.
const MAX_DEPTH: usize = 3;

fn line_block(line: &str) -> Block {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Block::Blank;
    }
    if is_rule(trimmed) {
        return Block::Rule;
    }
    let hashes = line.len() - line.trim_start_matches('#').len();
    if (1..=3).contains(&hashes) && line[hashes..].starts_with(' ') {
        return Block::Heading {
            level: hashes as u8,
            inline: inline(&line[hashes + 1..]),
        };
    }
    if let Some(rest) = line.trim_start().strip_prefix('>') {
        return Block::Quote {
            inline: inline(rest.strip_prefix(' ').unwrap_or(rest)),
        };
    }
    if let Some(item) = list_item(line) {
        return item;
    }
    Block::Paragraph {
        inline: inline(line),
    }
}

/// `---`, `***` or `___` alone, at least three.
fn is_rule(trimmed: &str) -> bool {
    let mut chars = trimmed.chars();
    let first = chars.next();
    matches!(first, Some('-' | '*' | '_'))
        && trimmed.chars().count() >= 3
        && chars.all(|c| Some(c) == first)
}

/// `- `, `* `, `+ ` or `<n>. `; depth is the leading indent / 2 (a tab counts 2), at most 3.
fn list_item(line: &str) -> Option<Block> {
    let body = line.trim_start_matches([' ', '\t']);
    let lead = &line[..line.len() - body.len()];
    let indent: usize = lead.chars().map(|c| if c == '\t' { 2 } else { 1 }).sum();
    let depth = (indent / 2).min(MAX_DEPTH) as u8;
    let (ordered, rest) =
        if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| body.strip_prefix(m)) {
            (None, rest)
        } else {
            let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let rest = body[digits..].strip_prefix(". ").filter(|_| digits > 0)?;
            (Some(body[..digits].parse::<u32>().ok()?), rest)
        };
    Some(Block::Item {
        ordered,
        depth,
        inline: inline(rest),
    })
}

/// Strips `**bold**`, `*italic*`, `~~strike~~`, `` `code` `` and `[text](url)` into runs over the stripped text
/// (character positions). `\` makes the next ASCII punctuation character plain; code spans are literal.
pub fn inline(text: &str) -> Inline {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Out {
        text: String::with_capacity(text.len()),
        len: 0,
        runs: Vec::new(),
        nesting: 0,
    };
    parse(&chars, &mut out);
    Inline {
        text: out.text,
        runs: out.runs,
    }
}

/// Deepest nesting of inline styles; deeper marks stay plain text (keeps the stack small on any input).
const MAX_NESTING: usize = 16;

struct Out {
    text: String,
    /// Characters in `text`.
    len: usize,
    runs: Vec<Run>,
    nesting: usize,
}

impl Out {
    fn push(&mut self, c: char) {
        self.text.push(c);
        self.len += 1;
    }

    /// Parses `content` as the inside of `style`; the run comes before the runs nested in it.
    fn styled(&mut self, content: &[char], style: Style) {
        let (at, start) = (self.runs.len(), self.len);
        self.nesting += 1;
        parse(content, self);
        self.nesting -= 1;
        if self.len > start {
            let run = Run {
                start,
                end: self.len,
                style,
            };
            self.runs.insert(at, run);
        }
    }
}

fn is_escape(s: &[char], i: usize) -> bool {
    s[i] == '\\' && s.get(i + 1).is_some_and(|c| c.is_ascii_punctuation())
}

/// Index of the backtick closing a code span opened at `open`, if the span is not empty.
fn code_close(s: &[char], open: usize) -> Option<usize> {
    let j = open + 1 + s[open + 1..].iter().position(|&c| c == '`')?;
    (j > open + 1).then_some(j)
}

/// Index after the token at `j`; an escape pair or a whole code span is one token.
fn step(s: &[char], j: usize) -> usize {
    if is_escape(s, j) {
        j + 2
    } else if s[j] == '`' {
        code_close(s, j).map_or(j + 1, |c| c + 1)
    } else {
        j + 1
    }
}

fn stars(s: &[char], j: usize) -> usize {
    s[j..].iter().take_while(|&&c| c == '*').count()
}

/// Whether content can start at `from` (an opener is not followed by a blank).
fn opens(s: &[char], from: usize) -> bool {
    s.get(from).is_some_and(|c| !c.is_whitespace())
}

/// Closing `want` stars (1 italic, 2 bold) for content starting at `from`, on a run after non-blank content.
/// Italic closes on the last star of an odd run, so `**` inside italic stays bold. Bold closes on the first two
/// stars of an even run (`**a****b**` is two bold runs) and on the last two of an odd one (`***x***`).
fn close_stars(s: &[char], from: usize, want: usize) -> Option<usize> {
    let mut j = from;
    while j < s.len() {
        if s[j] == '*' {
            let k = stars(s, j);
            let fits = if want == 1 { k % 2 == 1 } else { k >= 2 };
            if fits && j > from && !s[j - 1].is_whitespace() {
                return Some(if want == 1 { j + k - 1 } else { j + k % 2 });
            }
            j += k;
        } else {
            j = step(s, j);
        }
    }
    None
}

/// Closing `~~` for content starting at `from`.
fn close_strike(s: &[char], from: usize) -> Option<usize> {
    let mut j = from;
    while j + 1 < s.len() {
        if s[j] == '~' && s[j + 1] == '~' && j > from && !s[j - 1].is_whitespace() {
            return Some(j);
        }
        j = step(s, j);
    }
    None
}

/// The first `]` at or after `from`.
fn bracket_close(s: &[char], from: usize) -> Option<usize> {
    let mut j = from;
    while j < s.len() {
        if s[j] == ']' {
            return Some(j);
        }
        j = step(s, j);
    }
    None
}

/// Constructs whose closer is known to be missing in the rest of the slice: a failed search from one opener
/// also fails from every later one, so each kind is searched for at most once without success (linear time).
#[derive(Default)]
struct Dead {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: bool,
}

fn parse(s: &[char], out: &mut Out) {
    let mut dead = Dead::default();
    if out.nesting >= MAX_NESTING {
        dead = Dead {
            bold: true,
            italic: true,
            strike: true,
            code: true,
            link: true,
        };
    }
    // The `]` found for an earlier `[` is also the first `]` for every `[` before it.
    let mut bracket: Option<usize> = None;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if is_escape(s, i) {
            out.push(s[i + 1]);
            i += 2;
            continue;
        }
        match c {
            '`' if !dead.code => {
                if let Some(j) = code_close(s, i) {
                    let start = out.len;
                    s[i + 1..j].iter().for_each(|&c| out.push(c));
                    out.runs.push(Run {
                        start,
                        end: out.len,
                        style: Style::Code,
                    });
                    i = j + 1;
                    continue;
                }
                dead.code = !s[i + 1..].contains(&'`');
            }
            '*' => {
                if !dead.bold && s.get(i + 1) == Some(&'*') && opens(s, i + 2) {
                    if let Some(j) = close_stars(s, i + 2, 2) {
                        out.styled(&s[i + 2..j], Style::Bold);
                        i = j + 2;
                        continue;
                    }
                    dead.bold = true;
                }
                if !dead.italic && opens(s, i + 1) {
                    if let Some(j) = close_stars(s, i + 1, 1) {
                        out.styled(&s[i + 1..j], Style::Italic);
                        i = j + 1;
                        continue;
                    }
                    dead.italic = true;
                }
            }
            '~' if !dead.strike && s.get(i + 1) == Some(&'~') && opens(s, i + 2) => {
                if let Some(j) = close_strike(s, i + 2) {
                    out.styled(&s[i + 2..j], Style::Strike);
                    i = j + 2;
                    continue;
                }
                dead.strike = true;
            }
            '[' if !dead.link => {
                let close = match bracket.filter(|&b| b > i) {
                    Some(b) => Some(b),
                    None => bracket_close(s, i + 1),
                };
                bracket = close;
                match close {
                    None => dead.link = true,
                    Some(close) if close > i + 1 && s.get(close + 1) == Some(&'(') => {
                        match s[close + 2..].iter().position(|&c| c == ')') {
                            None => dead.link = true,
                            Some(n) => {
                                let paren = close + 2 + n;
                                let url: String = s[close + 2..paren].iter().collect();
                                let style = Style::Link(url.trim().to_string());
                                out.styled(&s[i + 1..close], style);
                                i = paren + 1;
                                continue;
                            }
                        }
                    }
                    Some(_) => {}
                }
            }
            _ => {}
        }
        out.push(c);
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_stop_at_three() {
        assert!(matches!(
            &render("### c")[0],
            Block::Heading { level: 3, .. }
        ));
        assert!(
            matches!(&render("#### d")[0], Block::Paragraph { inline } if inline.text == "#### d")
        );
        assert!(matches!(&render("#a")[0], Block::Paragraph { .. }));
    }
    #[test]
    fn lists_keep_depth_and_numbers() {
        let b = render("- a\n  - b\n    - c\n1. x\n7. z\n* s\n+ t");
        let items: Vec<(Option<u32>, u8)> = b
            .iter()
            .filter_map(|x| match x {
                Block::Item { ordered, depth, .. } => Some((*ordered, *depth)),
                _ => None,
            })
            .collect();
        assert_eq!(
            items,
            [
                (None, 0),
                (None, 1),
                (None, 2),
                (Some(1), 0),
                (Some(7), 0),
                (None, 0),
                (None, 0)
            ]
        );
    }
    #[test]
    fn fenced_code_is_not_interpreted() {
        assert_eq!(
            render("```\n**not bold**\n```"),
            [Block::Code {
                text: "**not bold**".into()
            }]
        );
        assert_eq!(
            render("```\nopen"),
            [Block::Code {
                text: "open".into()
            }]
        );
    }
    #[test]
    fn rules_quotes_and_blanks() {
        assert_eq!(
            render("---\n***\n___\n--\n> q\n"),
            [
                Block::Rule,
                Block::Rule,
                Block::Rule,
                Block::Paragraph {
                    inline: inline("--")
                },
                Block::Quote {
                    inline: inline("q")
                },
                Block::Blank
            ]
        );
    }
    #[test]
    fn inline_runs_use_character_positions() {
        let i = inline("a **b** *c* ~~d~~ `e` [f](http://x)");
        assert_eq!(i.text, "a b c d e f");
        assert_eq!(
            i.runs,
            [
                Run {
                    start: 2,
                    end: 3,
                    style: Style::Bold
                },
                Run {
                    start: 4,
                    end: 5,
                    style: Style::Italic
                },
                Run {
                    start: 6,
                    end: 7,
                    style: Style::Strike
                },
                Run {
                    start: 8,
                    end: 9,
                    style: Style::Code
                },
                Run {
                    start: 10,
                    end: 11,
                    style: Style::Link("http://x".into())
                }
            ]
        );
        assert_eq!(
            inline("**İğdır**").runs,
            [Run {
                start: 0,
                end: 5,
                style: Style::Bold
            }]
        );
        assert_eq!(
            inline(r"\*x\*"),
            Inline {
                text: "*x*".into(),
                runs: vec![]
            }
        );
        assert_eq!(
            inline("`**`").runs,
            [Run {
                start: 0,
                end: 2,
                style: Style::Code
            }]
        );
    }

    #[test]
    fn a_failed_opener_does_not_hide_later_marks() {
        let i = inline("2 ** 3 **b** [x] [y](u) ~~ ~~s~~");
        assert_eq!(i.text, "2 ** 3 b [x] y ~~ s");
        assert_eq!(
            i.runs,
            [
                Run {
                    start: 7,
                    end: 8,
                    style: Style::Bold
                },
                Run {
                    start: 13,
                    end: 14,
                    style: Style::Link("u".into())
                },
                Run {
                    start: 18,
                    end: 19,
                    style: Style::Strike
                },
            ]
        );
    }

    #[test]
    fn adjacent_bold_runs_stay_two_runs() {
        // What the format bar stores after bolding "Ubi" and then "kit" in "Ubikit".
        assert_eq!(
            inline("**Ubi****kit**"),
            Inline {
                text: "Ubikit".into(),
                runs: vec![
                    Run {
                        start: 0,
                        end: 3,
                        style: Style::Bold
                    },
                    Run {
                        start: 3,
                        end: 6,
                        style: Style::Bold
                    },
                ],
            }
        );
    }

    #[test]
    fn nested_runs_list_the_outer_one_first() {
        assert_eq!(
            inline("***x*** **a *b* c**").runs,
            [
                Run {
                    start: 0,
                    end: 1,
                    style: Style::Bold
                },
                Run {
                    start: 0,
                    end: 1,
                    style: Style::Italic
                },
                Run {
                    start: 2,
                    end: 7,
                    style: Style::Bold
                },
                Run {
                    start: 4,
                    end: 5,
                    style: Style::Italic
                },
            ]
        );
    }

    #[test]
    fn pathological_lines_stay_plain_without_deep_recursion() {
        let stars = "*".repeat(200_000);
        assert!(inline(&stars).text == stars);
        let deep = format!("{}x{}", "**".repeat(100_000), "**".repeat(100_000));
        assert!(inline(&deep).runs.len() <= MAX_NESTING);
        let open = format!("`{}", "[ *a ~~b ".repeat(50_000));
        let i = inline(&open);
        assert!(i.text == open && i.runs.is_empty());
    }
}
