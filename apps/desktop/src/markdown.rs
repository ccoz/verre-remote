use cpui::{t, FontWeight, IconName, Ui};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::theme::semantics;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InlineSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub link: Option<String>,
}

impl InlineSpan {
    fn same_style(&self, other: &Self) -> bool {
        self.bold == other.bold
            && self.italic == other.italic
            && self.strikethrough == other.strikethrough
            && self.code == other.code
            && self.link == other.link
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    Heading {
        level: u8,
        spans: Vec<InlineSpan>,
    },
    Paragraph(Vec<InlineSpan>),
    Code {
        lang: String,
        code: String,
    },
    Quote(Vec<InlineSpan>),
    ListItem {
        depth: usize,
        marker: String,
        spans: Vec<InlineSpan>,
    },
    Table {
        headers: Vec<Vec<InlineSpan>>,
        rows: Vec<Vec<Vec<InlineSpan>>>,
    },
    Rule,
}

fn push_span(target: &mut Vec<InlineSpan>, span: InlineSpan) {
    if span.text.is_empty() {
        return;
    }
    // Coalesce consecutive identical runs (especially fragmented CJK punctuation from pulldown-cmark)
    // so RichText never splits plain prose across redundant same-font seams.
    if !span.code {
        if let Some(last) = target.last_mut() {
            if last.same_style(&span) {
                last.text.push_str(&span.text);
                return;
            }
        }
    }
    target.push(span);
}

#[derive(Default)]
struct TableBuilder {
    in_head: bool,
    headers: Vec<Vec<InlineSpan>>,
    rows: Vec<Vec<Vec<InlineSpan>>>,
    current_row: Vec<Vec<InlineSpan>>,
    in_cell: bool,
    cell_spans: Vec<InlineSpan>,
}

pub(crate) fn parse_blocks(markdown: &str) -> Vec<Block> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(markdown, opts);
    let mut blocks = Vec::new();
    let mut current_spans: Vec<InlineSpan> = Vec::new();
    let mut bold_depth = 0usize;
    let mut italic_depth = 0usize;
    let mut strike_depth = 0usize;
    let mut link_url: Option<String> = None;
    let mut image_url: Option<String> = None;
    let mut image_alt = String::new();
    let mut in_code_block: Option<(String, String)> = None;
    let mut in_heading: Option<u8> = None;
    let mut quote_depth = 0usize;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut item_depth = 0usize;
    let mut pending_marker = String::new();
    let mut table: Option<TableBuilder> = None;

    let flush_spans = |spans: &mut Vec<InlineSpan>,
                       in_heading: Option<u8>,
                       quote_depth: usize,
                       item_depth: usize,
                       list_depth: usize,
                       pending_marker: &mut String,
                       blocks: &mut Vec<Block>| {
        if spans.is_empty() {
            return;
        }
        let taken = std::mem::take(spans);
        if let Some(level) = in_heading {
            blocks.push(Block::Heading {
                level,
                spans: taken,
            });
        } else if quote_depth > 0 {
            blocks.push(Block::Quote(taken));
        } else if item_depth > 0 {
            let marker = if pending_marker.is_empty() {
                "•".into()
            } else {
                std::mem::take(pending_marker)
            };
            blocks.push(Block::ListItem {
                depth: list_depth.saturating_sub(1),
                marker,
                spans: taken,
            });
        } else {
            blocks.push(Block::Paragraph(taken));
        }
    };

    for event in parser {
        match event {
            Event::Start(Tag::Table(_)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                table = Some(TableBuilder::default());
            }
            Event::End(TagEnd::Table) => {
                if let Some(tb) = table.take() {
                    if !tb.headers.is_empty() || !tb.rows.is_empty() {
                        blocks.push(Block::Table {
                            headers: tb.headers,
                            rows: tb.rows,
                        });
                    }
                }
            }
            Event::Start(Tag::TableHead) => {
                if let Some(tb) = table.as_mut() {
                    tb.in_head = true;
                    tb.current_row.clear();
                }
            }
            Event::End(TagEnd::TableHead) => {
                if let Some(tb) = table.as_mut() {
                    tb.headers = std::mem::take(&mut tb.current_row);
                    tb.in_head = false;
                }
            }
            Event::Start(Tag::TableRow) => {
                if let Some(tb) = table.as_mut() {
                    tb.current_row.clear();
                }
            }
            Event::End(TagEnd::TableRow) => {
                if let Some(tb) = table.as_mut() {
                    let row = std::mem::take(&mut tb.current_row);
                    if !row.is_empty() {
                        tb.rows.push(row);
                    }
                }
            }
            Event::Start(Tag::TableCell) => {
                if let Some(tb) = table.as_mut() {
                    tb.in_cell = true;
                    tb.cell_spans.clear();
                }
            }
            Event::End(TagEnd::TableCell) => {
                if let Some(tb) = table.as_mut() {
                    tb.in_cell = false;
                    let cell = std::mem::take(&mut tb.cell_spans);
                    tb.current_row.push(cell);
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                in_heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                in_heading = None;
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                quote_depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                quote_depth = quote_depth.saturating_sub(1);
            }
            Event::Start(Tag::List(start)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                list_stack.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                list_stack.pop();
            }
            Event::Start(Tag::Item) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                item_depth += 1;
                pending_marker = match list_stack.last_mut() {
                    Some(Some(num)) => {
                        let m = format!("{num}.");
                        *num += 1;
                        m
                    }
                    _ => "•".into(),
                };
            }
            Event::End(TagEnd::Item) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                item_depth = item_depth.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                in_code_block = Some((lang, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((lang, code)) = in_code_block.take() {
                    blocks.push(Block::Code {
                        lang,
                        code: code.trim_end_matches('\n').to_owned(),
                    });
                }
            }
            Event::Start(Tag::Strong) => bold_depth += 1,
            Event::End(TagEnd::Strong) => bold_depth = bold_depth.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic_depth += 1,
            Event::End(TagEnd::Emphasis) => italic_depth = italic_depth.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike_depth += 1,
            Event::End(TagEnd::Strikethrough) => strike_depth = strike_depth.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. }) => {
                link_url = Some(dest_url.to_string());
            }
            Event::End(TagEnd::Link) => {
                link_url = None;
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                image_url = Some(dest_url.to_string());
                image_alt.clear();
            }
            Event::End(TagEnd::Image) => {
                if let Some(url) = image_url.take() {
                    let label = if image_alt.trim().is_empty() {
                        "[image]".to_owned()
                    } else {
                        format!("[{}]", image_alt.trim())
                    };
                    image_alt.clear();
                    let span = InlineSpan {
                        text: label,
                        bold: bold_depth > 0,
                        italic: italic_depth > 0,
                        strikethrough: strike_depth > 0,
                        code: false,
                        link: Some(url),
                    };
                    let target = match table.as_mut().filter(|tb| tb.in_cell) {
                        Some(tb) => &mut tb.cell_spans,
                        None => &mut current_spans,
                    };
                    push_span(target, span);
                }
            }
            Event::Code(code) => {
                if image_url.is_some() {
                    image_alt.push_str(&code);
                } else {
                    let span = InlineSpan {
                        text: code.to_string(),
                        bold: bold_depth > 0,
                        italic: italic_depth > 0,
                        strikethrough: strike_depth > 0,
                        code: true,
                        link: link_url.clone(),
                    };
                    let target = match table.as_mut().filter(|tb| tb.in_cell) {
                        Some(tb) => &mut tb.cell_spans,
                        None => &mut current_spans,
                    };
                    push_span(target, span);
                }
            }
            Event::Text(text) => {
                if let Some((_, buf)) = in_code_block.as_mut() {
                    buf.push_str(&text);
                } else if image_url.is_some() {
                    image_alt.push_str(&text);
                } else {
                    let span = InlineSpan {
                        text: text.to_string(),
                        bold: bold_depth > 0,
                        italic: italic_depth > 0,
                        strikethrough: strike_depth > 0,
                        code: false,
                        link: link_url.clone(),
                    };
                    let target = match table.as_mut().filter(|tb| tb.in_cell) {
                        Some(tb) => &mut tb.cell_spans,
                        None => &mut current_spans,
                    };
                    push_span(target, span);
                }
            }
            Event::SoftBreak => {
                if let Some((_, buf)) = in_code_block.as_mut() {
                    buf.push('\n');
                } else {
                    let span = InlineSpan {
                        text: " ".into(),
                        bold: bold_depth > 0,
                        italic: italic_depth > 0,
                        strikethrough: strike_depth > 0,
                        code: false,
                        link: link_url.clone(),
                    };
                    let target = match table.as_mut().filter(|tb| tb.in_cell) {
                        Some(tb) => &mut tb.cell_spans,
                        None => &mut current_spans,
                    };
                    push_span(target, span);
                }
            }
            Event::HardBreak => {
                if let Some((_, buf)) = in_code_block.as_mut() {
                    buf.push('\n');
                } else {
                    let span = InlineSpan {
                        text: "\n".into(),
                        bold: bold_depth > 0,
                        italic: italic_depth > 0,
                        strikethrough: strike_depth > 0,
                        code: false,
                        link: link_url.clone(),
                    };
                    let target = match table.as_mut().filter(|tb| tb.in_cell) {
                        Some(tb) => &mut tb.cell_spans,
                        None => &mut current_spans,
                    };
                    push_span(target, span);
                }
            }
            Event::Rule => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    quote_depth,
                    item_depth,
                    list_stack.len(),
                    &mut pending_marker,
                    &mut blocks,
                );
                blocks.push(Block::Rule);
            }
            Event::TaskListMarker(checked) => {
                let span = InlineSpan {
                    text: if checked { "☑ " } else { "☐ " }.into(),
                    bold: false,
                    italic: false,
                    strikethrough: false,
                    code: false,
                    link: None,
                };
                push_span(&mut current_spans, span);
            }
            _ => {}
        }
    }

    flush_spans(
        &mut current_spans,
        in_heading,
        quote_depth,
        item_depth,
        list_stack.len(),
        &mut pending_marker,
        &mut blocks,
    );
    if let Some((lang, code)) = in_code_block.take() {
        blocks.push(Block::Code {
            lang,
            code: code.trim_end_matches('\n').to_owned(),
        });
    }
    if let Some(tb) = table.take() {
        if !tb.headers.is_empty() || !tb.rows.is_empty() {
            blocks.push(Block::Table {
                headers: tb.headers,
                rows: tb.rows,
            });
        }
    }
    blocks
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EffectiveFontKey {
    weight: u16,
    italic: bool,
    mono: bool,
    tabular_nums: bool,
}

fn render_spans(
    ui: &mut Ui<'_>,
    spans: &[InlineSpan],
    size: Option<f32>,
    inherited_semibold: bool,
) {
    let mut clicked_url: Option<String> = None;
    let base_weight = if inherited_semibold {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    };

    let rich = ui.rich_text::<String>(|r| {
        // Track previous non-padded run's effective font and trailing char so two adjacent runs
        // NEVER trigger CPUI 0.4.0's CJK `grouped = true` multi-run shaping overlap bug.
        let mut prev_run: Option<(EffectiveFontKey, bool)> = None;

        for span in spans {
            if span.text.is_empty() {
                continue;
            }
            let starts_non_ascii = span.text.chars().next().is_some_and(|c| !c.is_ascii());
            let ends_non_ascii = span.text.chars().next_back().is_some_and(|c| !c.is_ascii());

            if span.code {
                // Code runs have horizontal padding (`pad > 0`), so CPUI never groups them.
                let mut run = if let Some(url) = &span.link {
                    r.link(&span.text, url.clone()).mono()
                } else {
                    r.code(&span.text)
                };
                if span.strikethrough {
                    run = run.line_through();
                }
                let _ = run;
                prev_run = None;
                continue;
            }

            let weight = if span.link.is_some() {
                if span.bold {
                    if inherited_semibold {
                        FontWeight::BOLD
                    } else {
                        FontWeight::SEMIBOLD
                    }
                } else if inherited_semibold {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                }
            } else if span.bold {
                FontWeight::BOLD
            } else {
                base_weight
            };

            let mut tabular = span.strikethrough;
            let mut key = EffectiveFontKey {
                weight: weight.0,
                italic: span.italic,
                mono: false,
                tabular_nums: tabular,
            };

            // If an adjacent non-padded run has the exact same Font AND meets at non-ASCII|non-ASCII,
            // flip `tabular_nums` to keep CPUI from merging them into one fallback-font group.
            if let Some((prev_key, prev_non_ascii)) = prev_run {
                if prev_key == key && prev_non_ascii && starts_non_ascii {
                    tabular = !tabular;
                    key.tabular_nums = tabular;
                }
            }

            let mut run = if let Some(url) = &span.link {
                r.link(&span.text, url.clone())
            } else {
                r.text(&span.text)
            };
            if weight != base_weight {
                run = run.font_weight(weight);
            }
            if span.italic {
                run = run.italic();
            }
            if span.strikethrough {
                run = run.line_through().muted();
            }
            if tabular {
                run = run.tabular_nums(true);
            }
            let _ = run;

            prev_run = Some((key, ends_non_ascii));
        }
    });
    let rich = rich.w_fill().selectable();
    let rich = if let Some(sz) = size {
        rich.text_size(sz)
    } else {
        rich
    };
    if let Some(url) = rich.clicked_key() {
        clicked_url = Some(url);
    }
    if let Some(url) = clicked_url {
        ui.copy_text(&url);
        ui.toast(t!("timeline-copied-link")).description(url);
    }
}

/// Renders Markdown prose, inline code, links, headings, blockquotes, lists, tables, and fenced code blocks.
pub fn render_markdown(ui: &mut Ui<'_>, text: &str) {
    let theme = ui.theme();
    let sem = semantics(&theme);
    let blocks = parse_blocks(text);
    if blocks.is_empty() {
        ui.text(text).w_fill().selectable();
        return;
    }

    ui.column().w_fill().gap(8).children(|ui| {
        for (idx, block) in blocks.iter().enumerate() {
            ui.key(idx, |ui| match block {
                Block::Heading { level, spans } => {
                    let size = match level {
                        1 => theme.font_size + 5.0,
                        2 => theme.font_size + 3.0,
                        3 => theme.font_size + 1.5,
                        _ => theme.font_size,
                    };
                    ui.column().w_fill().pt(4).font_semibold().children(|ui| {
                        render_spans(ui, spans, Some(size), true);
                    });
                }
                Block::Paragraph(spans) => {
                    render_spans(ui, spans, None, false);
                }
                Block::Quote(spans) => {
                    ui.row()
                        .w_fill()
                        .pl(12)
                        .py(4)
                        .bg(theme.muted)
                        .rounded_sm()
                        .children(|ui| {
                            ui.column()
                                .w(3)
                                .h_fill()
                                .bg(theme.accent)
                                .rounded_full()
                                .children(|_| {});
                            ui.column().w_fill().pl(8).muted().children(|ui| {
                                render_spans(ui, spans, None, false);
                            });
                        });
                }
                Block::ListItem {
                    depth,
                    marker,
                    spans,
                } => {
                    let indent = (*depth).min(4) as f32 * 18.0;
                    ui.row().w_fill().pl(indent).gap(8).children(|ui| {
                        ui.text(marker).muted().w(20);
                        ui.column().w_fill().children(|ui| {
                            render_spans(ui, spans, None, false);
                        });
                    });
                }
                Block::Table { headers, rows } => {
                    let col_count = headers
                        .len()
                        .max(rows.iter().map(Vec::len).max().unwrap_or(0))
                        .max(1);
                    ui.column()
                        .w_fill()
                        .bg(theme.surface)
                        .bordered()
                        .rounded(10)
                        .children(|ui| {
                            if !headers.is_empty() {
                                ui.row()
                                    .w_fill()
                                    .bg(sem.code_header_bg)
                                    .px(10)
                                    .py(7)
                                    .gap(12)
                                    .font_semibold()
                                    .children(|ui| {
                                        for c in 0..col_count {
                                            ui.key(("th", c), |ui| {
                                                ui.column().w_fill().children(|ui| {
                                                    if let Some(cell) = headers.get(c) {
                                                        render_spans(
                                                            ui,
                                                            cell,
                                                            Some(theme.font_size_sm),
                                                            true,
                                                        );
                                                    }
                                                });
                                            });
                                        }
                                    });
                                if !rows.is_empty() {
                                    ui.separator();
                                }
                            }
                            for (r_idx, row) in rows.iter().enumerate() {
                                ui.key(("tr", r_idx), |ui| {
                                    if r_idx > 0 {
                                        ui.separator();
                                    }
                                    ui.row().w_fill().px(10).py(6).gap(12).children(|ui| {
                                        for c in 0..col_count {
                                            ui.key(("td", c), |ui| {
                                                ui.column().w_fill().children(|ui| {
                                                    if let Some(cell) = row.get(c) {
                                                        render_spans(
                                                            ui,
                                                            cell,
                                                            Some(theme.font_size_sm),
                                                            false,
                                                        );
                                                    }
                                                });
                                            });
                                        }
                                    });
                                });
                            }
                        });
                }
                Block::Code { lang, code } => {
                    ui.column()
                        .w_fill()
                        .bg(sem.code_bg)
                        .bordered()
                        .rounded(10)
                        .children(|ui| {
                            ui.row()
                                .w_fill()
                                .px(12)
                                .py(6)
                                .items_center()
                                .bg(sem.code_header_bg)
                                .children(|ui| {
                                    let label = if lang.is_empty() {
                                        "text"
                                    } else {
                                        lang.as_str()
                                    };
                                    ui.text(label).text_sm().muted().mono();
                                    ui.spacer();
                                    if ui
                                        .button(t!("action-copy"))
                                        .icon(IconName::Copy)
                                        .icon_only()
                                        .tooltip(t!("action-copy"))
                                        .small()
                                        .ghost()
                                        .clicked()
                                    {
                                        ui.copy_text(code);
                                        ui.toast(t!("timeline-copied-code"));
                                    }
                                });
                            ui.separator();
                            ui.scroll()
                                .w_fill()
                                .max_h(360)
                                .both_axes()
                                .px(14)
                                .py(12)
                                .children(|ui| {
                                    ui.text(code).mono().text_sm().selectable();
                                });
                        });
                }
                Block::Rule => {
                    ui.separator();
                }
            });
        }
    });
}

/// Classifies each line in a unified diff without mistaking changed lines starting with
/// `+++` or `---` inside a hunk for file headers (matching Verre commit b861274).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Header,
    Hunk,
    Add,
    Del,
    Context,
}

pub fn classify_unified_diff_lines(diff_text: &str) -> Vec<(DiffLineKind, &str)> {
    let lines: Vec<&str> = diff_text.lines().collect();
    let has_hunk = lines.iter().any(|l| l.starts_with("@@"));
    let mut in_hunk = false;
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        if !has_hunk {
            let kind = if line.starts_with('+') {
                DiffLineKind::Add
            } else if line.starts_with('-') {
                DiffLineKind::Del
            } else {
                DiffLineKind::Context
            };
            out.push((kind, line));
            continue;
        }
        if line.starts_with("diff --git") {
            in_hunk = false;
            out.push((DiffLineKind::Header, line));
        } else if line.starts_with("@@") {
            in_hunk = true;
            out.push((DiffLineKind::Hunk, line));
        } else if !in_hunk
            && (line.starts_with("--- ") || line.starts_with("+++ ") || line.starts_with("index "))
        {
            out.push((DiffLineKind::Header, line));
        } else if line.starts_with('+') {
            out.push((DiffLineKind::Add, line));
        } else if line.starts_with('-') {
            out.push((DiffLineKind::Del, line));
        } else {
            out.push((DiffLineKind::Context, line));
        }
    }
    out
}

/// Renders a colorized unified diff block (read-only).
pub fn render_unified_diff(ui: &mut Ui<'_>, diff_text: &str) {
    let theme = ui.theme();
    let sem = semantics(&theme);
    let classified = classify_unified_diff_lines(diff_text);

    ui.column()
        .w_fill()
        .bg(sem.code_bg)
        .bordered()
        .rounded_md()
        .py(4)
        .children(|ui| {
            for (i, (kind, line)) in classified.iter().take(600).enumerate() {
                ui.key(i, |ui| {
                    let (bg, fg) = match kind {
                        DiffLineKind::Header => (theme.muted, theme.muted_foreground),
                        DiffLineKind::Hunk => (sem.diff_hunk_bg, sem.diff_hunk_fg),
                        DiffLineKind::Add => (sem.diff_add_bg, sem.diff_add_fg),
                        DiffLineKind::Del => (sem.diff_del_bg, sem.diff_del_fg),
                        DiffLineKind::Context => (sem.code_bg, theme.foreground),
                    };
                    ui.row().w_fill().px(10).py(1).bg(bg).children(|ui| {
                        ui.text(*line).mono().text_sm().text_color(fg).selectable();
                    });
                });
            }
            if classified.len() > 600 {
                ui.row().w_fill().px(10).py(6).children(|ui| {
                    ui.text(t!(
                        "timeline-diff-truncated",
                        count = classified.len() - 600
                    ))
                    .text_sm()
                    .muted();
                });
            }
        });
}
