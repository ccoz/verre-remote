use cpui::{t, IconName, Ui};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::theme::semantics;

#[derive(Debug, Clone)]
enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    Code(String),
    Link { text: String, url: String },
}

#[derive(Debug, Clone)]
enum Block {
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
        marker: String,
        spans: Vec<InlineSpan>,
    },
    Rule,
}

fn parse_blocks(markdown: &str) -> Vec<Block> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(markdown, opts);
    let mut blocks = Vec::new();
    let mut current_spans: Vec<InlineSpan> = Vec::new();
    let mut bold = false;
    let mut italic = false;
    let mut link_url: Option<String> = None;
    let mut in_code_block: Option<(String, String)> = None;
    let mut in_heading: Option<u8> = None;
    let mut in_quote = false;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut in_list_item = false;
    let mut pending_marker = String::new();

    let flush_spans = |spans: &mut Vec<InlineSpan>,
                       in_heading: Option<u8>,
                       in_quote: bool,
                       in_list_item: bool,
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
        } else if in_quote {
            blocks.push(Block::Quote(taken));
        } else if in_list_item {
            let marker = if pending_marker.is_empty() {
                "•".into()
            } else {
                std::mem::take(pending_marker)
            };
            blocks.push(Block::ListItem {
                marker,
                spans: taken,
            });
        } else {
            blocks.push(Block::Paragraph(taken));
        }
    };

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    in_quote,
                    in_list_item,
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
                    in_quote,
                    in_list_item,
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
                    in_quote,
                    in_list_item,
                    &mut pending_marker,
                    &mut blocks,
                );
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    in_quote,
                    in_list_item,
                    &mut pending_marker,
                    &mut blocks,
                );
                in_quote = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    in_quote,
                    in_list_item,
                    &mut pending_marker,
                    &mut blocks,
                );
                in_quote = false;
            }
            Event::Start(Tag::List(start)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    in_quote,
                    in_list_item,
                    &mut pending_marker,
                    &mut blocks,
                );
                list_stack.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                list_stack.pop();
            }
            Event::Start(Tag::Item) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    in_quote,
                    in_list_item,
                    &mut pending_marker,
                    &mut blocks,
                );
                in_list_item = true;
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
                    in_quote,
                    in_list_item,
                    &mut pending_marker,
                    &mut blocks,
                );
                in_list_item = false;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    in_quote,
                    in_list_item,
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
            Event::Start(Tag::Strong) => bold = true,
            Event::End(TagEnd::Strong) => bold = false,
            Event::Start(Tag::Emphasis) => italic = true,
            Event::End(TagEnd::Emphasis) => italic = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                link_url = Some(dest_url.to_string());
            }
            Event::End(TagEnd::Link) => {
                link_url = None;
            }
            Event::Code(code) => {
                current_spans.push(InlineSpan::Code(code.to_string()));
            }
            Event::Text(text) => {
                if let Some((_, buf)) = in_code_block.as_mut() {
                    buf.push_str(&text);
                } else if let Some(url) = &link_url {
                    current_spans.push(InlineSpan::Link {
                        text: text.to_string(),
                        url: url.clone(),
                    });
                } else if bold {
                    current_spans.push(InlineSpan::Bold(text.to_string()));
                } else if italic {
                    current_spans.push(InlineSpan::Italic(text.to_string()));
                } else {
                    current_spans.push(InlineSpan::Text(text.to_string()));
                }
            }
            Event::SoftBreak => {
                if let Some((_, buf)) = in_code_block.as_mut() {
                    buf.push('\n');
                } else {
                    current_spans.push(InlineSpan::Text(" ".into()));
                }
            }
            Event::HardBreak => {
                if let Some((_, buf)) = in_code_block.as_mut() {
                    buf.push('\n');
                } else {
                    current_spans.push(InlineSpan::Text("\n".into()));
                }
            }
            Event::Rule => {
                flush_spans(
                    &mut current_spans,
                    in_heading,
                    in_quote,
                    in_list_item,
                    &mut pending_marker,
                    &mut blocks,
                );
                blocks.push(Block::Rule);
            }
            Event::TaskListMarker(checked) => {
                current_spans.push(InlineSpan::Text(
                    if checked { "[x] " } else { "[ ] " }.into(),
                ));
            }
            _ => {}
        }
    }

    flush_spans(
        &mut current_spans,
        in_heading,
        in_quote,
        in_list_item,
        &mut pending_marker,
        &mut blocks,
    );
    if let Some((lang, code)) = in_code_block.take() {
        blocks.push(Block::Code {
            lang,
            code: code.trim_end_matches('\n').to_owned(),
        });
    }
    blocks
}

fn render_spans(ui: &mut Ui<'_>, spans: &[InlineSpan], size: Option<f32>) {
    let mut clicked_url: Option<String> = None;
    let rich = ui.rich_text::<String>(|r| {
        for span in spans {
            match span {
                InlineSpan::Text(t) => {
                    r.text(t);
                }
                InlineSpan::Bold(t) => {
                    r.bold(t);
                }
                InlineSpan::Italic(t) => {
                    r.italic(t);
                }
                InlineSpan::Code(t) => {
                    r.code(t);
                }
                InlineSpan::Link { text, url } => {
                    r.link(text, url.clone());
                }
            }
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

/// Renders Markdown prose, inline code, links, headings, blockquotes, lists, and fenced code blocks.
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
                        render_spans(ui, spans, Some(size));
                    });
                }
                Block::Paragraph(spans) => {
                    render_spans(ui, spans, None);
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
                                render_spans(ui, spans, None);
                            });
                        });
                }
                Block::ListItem { marker, spans } => {
                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.text(marker).muted().w(20);
                        ui.column().w_fill().children(|ui| {
                            render_spans(ui, spans, None);
                        });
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

/// Renders a colorized unified diff block (read-only).
pub fn render_unified_diff(ui: &mut Ui<'_>, diff_text: &str) {
    let theme = ui.theme();
    let sem = semantics(&theme);
    let lines: Vec<&str> = diff_text.lines().collect();

    ui.column()
        .w_fill()
        .bg(sem.code_bg)
        .bordered()
        .rounded_md()
        .py(4)
        .children(|ui| {
            for (i, line) in lines.iter().take(600).enumerate() {
                ui.key(i, |ui| {
                    let (bg, fg) = if line.starts_with("+++") || line.starts_with("---") {
                        (theme.muted, theme.muted_foreground)
                    } else if line.starts_with("@@") {
                        (sem.diff_hunk_bg, sem.diff_hunk_fg)
                    } else if line.starts_with('+') {
                        (sem.diff_add_bg, sem.diff_add_fg)
                    } else if line.starts_with('-') {
                        (sem.diff_del_bg, sem.diff_del_fg)
                    } else {
                        (sem.code_bg, theme.foreground)
                    };
                    ui.row().w_fill().px(10).py(1).bg(bg).children(|ui| {
                        ui.text(*line).mono().text_sm().text_color(fg).selectable();
                    });
                });
            }
            if lines.len() > 600 {
                ui.row().w_fill().px(10).py(6).children(|ui| {
                    ui.text(t!("timeline-diff-truncated", count = lines.len() - 600))
                        .text_sm()
                        .muted();
                });
            }
        });
}
