use tower_lsp::lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position};

use crate::stdlib::{lookup_keyword, lookup_std_entry, methods_for_type, ATTR_DOCS};
use crate::text::{dot_prefix_before_offset, qualified_path_at_offset, word_at_offset};
use crate::workspace::{DocumentState, Workspace};

/// Return hover immediately for Blood keywords and `@` attributes so hovering
/// syntax like `needs`, `fails`, `provide`, or `@derive` shows language documentation
/// even when an enclosing declaration spans the line.
pub fn provide_keyword_or_attr_hover(doc: &DocumentState, pos: Position) -> Option<Hover> {
    let offset = doc.parsed.line_index.position_to_offset(&doc.text, pos);
    let (word, w_start, w_end) = word_at_offset(&doc.text, offset)?;

    if w_start > 0 && doc.text.as_bytes()[w_start - 1] == b'@' {
        if let Some(attr) = ATTR_DOCS.iter().find(|a| a.name == word) {
            let value = format!("```blood\n{}\n```\n\n{}", attr.detail, attr.doc);
            return Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(doc.parsed.range_for(&doc.text, w_start - 1, w_end)),
            });
        }
    }

    if let Some(kw) = lookup_keyword(&word) {
        let range = doc.parsed.range_for(&doc.text, w_start, w_end);
        let value = format!(
            "**Blood keyword `{}`** — {}\n\n{}",
            kw.keyword, kw.summary, kw.detail
        );
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(range),
        });
    }

    None
}

/// Provide local/stdlib/keyword hover information when upstream `blood lsp` is disabled or
/// returns `null` (for example on keywords, attributes, stdlib paths, or incomplete code).
pub fn provide_local_hover(
    workspace: &Workspace,
    doc: &DocumentState,
    pos: Position,
) -> Option<Hover> {
    if let Some(h) = provide_keyword_or_attr_hover(doc, pos) {
        return Some(h);
    }

    let offset = doc.parsed.line_index.position_to_offset(&doc.text, pos);

    // 1. Attribute hover (`@derive`, `@overflow`, `@budget`, ...)
    if let Some((word, w_start, w_end)) = word_at_offset(&doc.text, offset) {
        if w_start > 0 && doc.text.as_bytes()[w_start - 1] == b'@' {
            if let Some(attr) = ATTR_DOCS.iter().find(|a| a.name == word) {
                let value = format!("```blood\n{}\n```\n\n{}", attr.detail, attr.doc);
                return Some(Hover {
                    contents: HoverContents::Markup(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value,
                    }),
                    range: Some(doc.parsed.range_for(&doc.text, w_start - 1, w_end)),
                });
            }
        }
    }

    // 2. Qualified stdlib path hover (`std.sys.Fs.read_text`, `std.sys.Host`, ...).
    // Bare prelude names (`Map`, `Vec`, …) resolve through their `std.` path.
    if let Some((qpath, q_start, q_end)) = qualified_path_at_offset(&doc.text, offset) {
        let bare_std = if qpath.contains('.') {
            None
        } else {
            workspace
                .std_sig(&format!("std.{qpath}"))
                .map(|sig| format!("```blood\n{}\n```", sig.signature))
                .or_else(|| {
                    lookup_std_entry(&format!("std.{qpath}")).map(|entry| {
                        format!(
                            "```blood\n{}: {}\n```\n\n{}",
                            entry.path, entry.detail, entry.doc
                        )
                    })
                })
        };
        if let Some(value) = bare_std {
            return Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(doc.parsed.range_for(&doc.text, q_start, q_end)),
            });
        }
        if let Some(sig) = workspace.std_sig(&qpath) {
            let value = format!("```blood\n{}\n```", sig.signature);
            return Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(doc.parsed.range_for(&doc.text, q_start, q_end)),
            });
        }
        if let Some(entry) = lookup_std_entry(&qpath) {
            let value = format!(
                "```blood\n{}: {}\n```\n\n{}",
                entry.path, entry.detail, entry.doc
            );
            return Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(doc.parsed.range_for(&doc.text, q_start, q_end)),
            });
        }
    }

    let (word, w_start, w_end) = word_at_offset(&doc.text, offset)?;
    let range = doc.parsed.range_for(&doc.text, w_start, w_end);

    // 3. Keyword hover with Blood language laws
    if let Some(kw) = lookup_keyword(&word) {
        let value = format!(
            "**Blood keyword `{}`** — {}\n\n{}",
            kw.keyword, kw.summary, kw.detail
        );
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(range),
        });
    }

    // 4. Member access hover (`p.x`, `s.len()`, `pt.norm()`)
    if let Some((receiver, _)) = dot_prefix_before_offset(&doc.text, w_end) {
        if !receiver.is_empty() {
            if let Some(rec_ty) = workspace.infer_expr_type(doc, &receiver, w_start) {
                if let Some((_, type_decl)) = workspace.find_type_decl(&rec_ty) {
                    if let Some(field) = type_decl.fields.iter().find(|f| f.name == word) {
                        let mut value = format!(
                            "```blood\n(field) {}.{}: {}\n```",
                            type_decl.name, field.name, field.ty
                        );
                        if let Some(doc_str) = &field.doc {
                            value.push_str("\n\n");
                            value.push_str(doc_str);
                        }
                        return Some(Hover {
                            contents: HoverContents::Markup(MarkupContent {
                                kind: MarkupKind::Markdown,
                                value,
                            }),
                            range: Some(range),
                        });
                    }
                    if let Some((_, m)) = workspace
                        .find_methods_for_type(&type_decl.name)
                        .into_iter()
                        .find(|(_, m)| m.name == word)
                    {
                        return Some(decl_hover(&m, range));
                    }
                }
                if let Some(m) = methods_for_type(&rec_ty)
                    .into_iter()
                    .find(|m| m.name == word)
                {
                    let value = format!(
                        "```blood\n{}.{}: {}\n```\n\n{}",
                        m.receiver, m.name, m.signature, m.doc
                    );
                    return Some(Hover {
                        contents: HoverContents::Markup(MarkupContent {
                            kind: MarkupKind::Markdown,
                            value,
                        }),
                        range: Some(range),
                    });
                }
                let recv_base = crate::workspace::receiver_base_name(&rec_ty);
                if let Some(sig) = workspace.std_method_sig(&recv_base, &word) {
                    let value = format!("```blood\n{}\n```", sig.signature);
                    return Some(Hover {
                        contents: HoverContents::Markup(MarkupContent {
                            kind: MarkupKind::Markdown,
                            value,
                        }),
                        range: Some(range),
                    });
                }
            }
        }
    }

    provide_binding_or_decl_hover(workspace, doc, &word, offset, range)
}

/// Hover for symbols defined in the current workspace overlay: locals,
/// parameters, and workspace declarations. The server consults this
/// *before* upstream `blood lsp`, whose definition index is a snapshot
/// that lags buffer edits - for a function defined seconds ago upstream
/// answers with a stale neighbouring declaration or nothing at all,
/// while the overlay (reparsed on every `didChange`) is current.
pub fn provide_fresh_hover(
    workspace: &crate::workspace::Workspace,
    doc: &DocumentState,
    pos: Position,
) -> Option<Hover> {
    let offset = doc.parsed.line_index.position_to_offset(&doc.text, pos);
    let (word, w_start, w_end) = word_at_offset(&doc.text, offset)?;
    let range = doc.parsed.range_for(&doc.text, w_start, w_end);
    provide_binding_or_decl_hover(workspace, doc, &word, offset, range)
}

fn provide_binding_or_decl_hover(
    workspace: &crate::workspace::Workspace,
    doc: &DocumentState,
    word: &str,
    offset: usize,
    range: tower_lsp::lsp_types::Range,
) -> Option<Hover> {
    // 5. Local variable hover
    if let Some(local) = doc.parsed.find_local_at(word, offset) {
        let ty = workspace
            .infer_expr_type(doc, word, offset)
            .unwrap_or_else(|| "unknown".to_string());
        let value = format!("```blood\nlet {}: {}\n```", local.name, ty);
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            }),
            range: Some(range),
        });
    }

    // 6. Enclosing function parameter hover
    if let Some(enclosing) = doc.parsed.enclosing_fn(offset) {
        if let Some(param) = enclosing.params.iter().find(|p| p.name == word) {
            let prefix = param
                .modifier
                .as_deref()
                .map(|m| format!("{m} "))
                .unwrap_or_default();
            let value = format!(
                "```blood\n(parameter) {}{}: {}\n```",
                prefix, param.name, param.ty
            );
            return Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(range),
            });
        }
    }

    // 7. Workspace declaration hover
    if let Some((_, decl)) = workspace.find_decls_by_name(word, Some(&doc.uri)).first() {
        return Some(decl_hover(decl, range));
    }

    None
}

fn decl_hover(decl: &crate::parser::Decl, range: tower_lsp::lsp_types::Range) -> Hover {
    let mut md = format!("```blood\n{}\n```", decl.signature);
    if let Some(ns) = &decl.namespace {
        md.push_str(&format!("\n\n*Namespace:* `{ns}`"));
    }
    if !decl.needs.is_empty() {
        md.push_str(&format!("\n\n*Needs:* `{}`", decl.needs.join(", ")));
    }
    if !decl.fails.is_empty() {
        md.push_str(&format!("\n\n*Fails:* `{}`", decl.fails.join(", ")));
    }
    if let Some(doc_str) = &decl.doc {
        md.push_str("\n\n---\n\n");
        md.push_str(doc_str);
    }
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: md,
        }),
        range: Some(range),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;
    use tower_lsp::lsp_types::Url;

    #[test]
    fn bare_prelude_type_hover_resolves_to_std() {
        let ws = Workspace::new();
        let uri = Url::parse("file:///tmp/hover.blood").unwrap();
        let src =
            "namespace demo\n\npub fn demo() {\n    let m = Map.new()\n    let v = Vec.new()\n}\n";
        ws.open_doc(uri.clone(), src.to_string(), 1);
        let doc = ws.get(&uri).unwrap();
        for (needle, want) in [("Map.new", "std.Map"), ("Vec.new", "std.Vec")] {
            let off = src.find(needle).unwrap() + 1;
            let pos = doc.parsed.line_index.offset_to_position(&doc.text, off);
            let hover = provide_local_hover(&ws, &doc, pos).expect("hover");
            let text = match hover.contents {
                HoverContents::Markup(m) => m.value,
                _ => panic!("markup expected"),
            };
            assert!(text.contains(want), "{needle}: {text}");
        }
    }
}
