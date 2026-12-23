use std::path::{Path, PathBuf};
use std::sync::Arc;

use dashmap::DashMap;
use tower_lsp::lsp_types::Url;
use walkdir::WalkDir;

use crate::parser::{infer_literal_type, parse_document, Decl, DeclKind, ParsedDoc};
use crate::stdlib::methods_for_type;
use crate::stdsig::{load_std_sigs, StdSig, StdSigTable};

#[derive(Debug, Clone)]
pub struct DocumentState {
    pub uri: Url,
    pub text: String,
    pub version: Option<i32>,
    pub is_open: bool,
    pub parsed: Arc<ParsedDoc>,
}

/// Multi-file Blood workspace index with live open-document overlays.
#[derive(Debug, Default)]
pub struct Workspace {
    pub docs: DashMap<Url, DocumentState>,
    root_path: std::sync::RwLock<Option<PathBuf>>,
    blood_bin: std::sync::RwLock<String>,
    std_sigs: std::sync::OnceLock<StdSigTable>,
}

impl Workspace {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_blood_bin(&self, bin: impl Into<String>) {
        if let Ok(mut guard) = self.blood_bin.write() {
            *guard = bin.into();
        }
    }

    /// Load the std signature table from the compiler (`blood map --sig
    /// 'std.*'`). Idempotent: only the first call runs the compiler.
    /// Intended to be called from a background thread during `initialize`.
    pub fn load_std_sigs(&self) {
        if self.std_sigs.get().is_some() {
            return;
        }
        let bin = self.blood_bin.read().map(|g| g.clone()).unwrap_or_default();
        let bin = if bin.trim().is_empty() {
            "blood".to_string()
        } else {
            bin
        };
        let table = load_std_sigs(&bin);
        let _ = self.std_sigs.set(table);
    }

    /// Test/support hook: install a pre-parsed signature table.
    pub fn set_std_sigs(&self, table: StdSigTable) {
        let _ = self.std_sigs.set(table);
    }

    pub fn std_sig(&self, path: &str) -> Option<&StdSig> {
        self.std_sigs.get().and_then(|t| t.get(path))
    }

    pub fn std_methods_for_receiver(&self, receiver_base: &str) -> Vec<&StdSig> {
        match self.std_sigs.get() {
            Some(t) => t.methods_for_receiver(receiver_base),
            None => Vec::new(),
        }
    }

    pub fn std_method_sig(&self, receiver_base: &str, method: &str) -> Option<&StdSig> {
        self.std_sigs
            .get()
            .and_then(|t| t.get_method(receiver_base, method))
    }

    pub fn std_sig_children(&self, prefix: &str) -> Vec<(String, Option<&StdSig>)> {
        match self.std_sigs.get() {
            Some(t) => t.children_of(prefix),
            None => Vec::new(),
        }
    }

    pub fn std_sigs_ready(&self) -> bool {
        self.std_sigs.get().is_some_and(|t| !t.is_empty())
    }

    pub fn set_root(&self, root: PathBuf) {
        if let Ok(mut guard) = self.root_path.write() {
            *guard = Some(root);
        }
    }

    pub fn root(&self) -> Option<PathBuf> {
        self.root_path.read().ok().and_then(|g| g.clone())
    }

    /// Scan all `.blood` files under `root` (excluding `.blood/`, `.git/`, `target/`, `node_modules/`).
    pub fn index_root(&self, root: &Path) {
        self.set_root(root.to_path_buf());
        let walker = WalkDir::new(root)
            .follow_links(false)
            .max_depth(12)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                if e.depth() > 0 && e.file_type().is_dir() {
                    return !matches!(
                        name.as_ref(),
                        ".blood" | ".git" | "target" | "node_modules" | "dist" | "out"
                    );
                }
                true
            });

        for entry in walker.flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("blood") {
                continue;
            }
            let Ok(uri) = Url::from_file_path(path) else {
                continue;
            };
            // Don't overwrite already-open editor buffers
            if self.docs.get(&uri).is_some_and(|d| d.is_open) {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(path) {
                let parsed = Arc::new(parse_document(&text));
                self.docs.insert(
                    uri.clone(),
                    DocumentState {
                        uri,
                        text,
                        version: None,
                        is_open: false,
                        parsed,
                    },
                );
            }
        }
    }

    pub fn open_doc(&self, uri: Url, text: String, version: i32) {
        let parsed = Arc::new(parse_document(&text));
        self.docs.insert(
            uri.clone(),
            DocumentState {
                uri,
                text,
                version: Some(version),
                is_open: true,
                parsed,
            },
        );
    }

    pub fn update_doc(&self, uri: &Url, text: String, version: i32) {
        let parsed = Arc::new(parse_document(&text));
        self.docs.insert(
            uri.clone(),
            DocumentState {
                uri: uri.clone(),
                text,
                version: Some(version),
                is_open: true,
                parsed,
            },
        );
    }

    pub fn close_doc(&self, uri: &Url) {
        if let Ok(path) = uri.to_file_path() {
            if let Ok(disk_text) = std::fs::read_to_string(&path) {
                let parsed = Arc::new(parse_document(&disk_text));
                self.docs.insert(
                    uri.clone(),
                    DocumentState {
                        uri: uri.clone(),
                        text: disk_text,
                        version: None,
                        is_open: false,
                        parsed,
                    },
                );
                return;
            }
        }
        self.docs.remove(uri);
    }

    pub fn get(&self, uri: &Url) -> Option<DocumentState> {
        self.docs.get(uri).map(|r| r.clone())
    }

    /// Find all declarations matching `name` across the workspace (prioritizing `current_uri`).
    pub fn find_decls_by_name(&self, name: &str, current_uri: Option<&Url>) -> Vec<(Url, Decl)> {
        let mut results = Vec::new();
        for entry in self.docs.iter() {
            let uri = entry.key();
            for d in &entry.value().parsed.decls {
                if d.name == name {
                    results.push((uri.clone(), d.clone()));
                }
            }
        }
        if let Some(cur) = current_uri {
            results.sort_by_key(|(u, _)| if u == cur { 0 } else { 1 });
        }
        results
    }

    /// Find a struct or enum declaration by type name across the workspace.
    pub fn find_type_decl(&self, type_name: &str) -> Option<(Url, Decl)> {
        let clean = strip_generic_and_view(type_name);
        let short = clean.rsplit('.').next().unwrap_or(clean);
        for entry in self.docs.iter() {
            for d in &entry.value().parsed.decls {
                if matches!(d.kind, DeclKind::Struct | DeclKind::Enum | DeclKind::Trait)
                    && d.name == short
                {
                    return Some((entry.key().clone(), d.clone()));
                }
            }
        }
        None
    }

    /// Find all methods declared for `type_name` (via `fn Type.method(...)` or `impl Type { ... }`).
    pub fn find_methods_for_type(&self, type_name: &str) -> Vec<(Url, Decl)> {
        let clean = strip_generic_and_view(type_name);
        let short = clean.rsplit('.').next().unwrap_or(clean);
        let mut out = Vec::new();
        for entry in self.docs.iter() {
            for d in &entry.value().parsed.decls {
                if d.kind == DeclKind::Method && d.receiver_type.as_deref() == Some(short) {
                    out.push((entry.key().clone(), d.clone()));
                }
            }
        }
        out
    }

    /// Infer the type of an expression or identifier `expr` at `offset` within `doc`.
    ///
    /// Resolution order: locals (explicit type, then RHS, applying any
    /// destructuring pattern), enclosing-fn parameters, literals,
    /// `??`/comparison/arithmetic operators, indexing, calls (qualified std
    /// signatures loaded from the compiler, workspace functions, methods on
    /// a known receiver via workspace decls, builtin method docs, and the
    /// std method index), field access, then bare type/const names.
    /// Anything unresolvable returns `None` - callers decide how to display
    /// that; inference never invents a type.
    pub fn infer_expr_type(
        &self,
        doc: &DocumentState,
        expr: &str,
        offset: usize,
    ) -> Option<String> {
        self.infer_inner(doc, expr, offset, 0)
    }

    fn infer_inner(
        &self,
        doc: &DocumentState,
        expr: &str,
        offset: usize,
        depth: usize,
    ) -> Option<String> {
        if depth > 16 {
            return None;
        }
        let mut trimmed = expr.trim().trim_end_matches(';').trim();
        if trimmed.is_empty() {
            return None;
        }
        // Strip a fully-wrapping pair of parens.
        if trimmed.starts_with('(')
            && matching_delim(trimmed, 0, b'(', b')') == Some(trimmed.len() - 1)
        {
            trimmed = trimmed[1..trimmed.len() - 1].trim();
        }
        // `try { … }` - infer from the last statement line inside the block.
        if let Some(rest) = trimmed.strip_prefix("try") {
            // Only the keyword form (`try {`, `try{`), not an identifier
            // such as `try_something`.
            let rest = rest.trim_start();
            if rest.starts_with('{') {
                if let Some(close) = matching_delim(rest, 0, b'{', b'}') {
                    let inner = &rest[1..close];
                    let tail = rest[close + 1..].trim();
                    let has_catch = tail.starts_with("catch");
                    if let Some(last) = last_statement_line(inner) {
                        if let Some(ty) = self.infer_inner(doc, last, offset, depth + 1) {
                            // A catch handler unwraps a Result body the
                            // way `?` does; `fails`-style signatures
                            // already report the plain value type.
                            return Some(if has_catch {
                                unwrap_result_or_option(&ty)
                            } else {
                                ty
                            });
                        }
                    }
                    // Body did not resolve: fall back to a catch arm value.
                    if has_catch {
                        if let Some(ty) = self.infer_catch_arm(doc, tail, offset, depth) {
                            return Some(ty);
                        }
                    }
                    return None;
                }
            }
        }
        // `expr catch { … }` - the value type is the unwrapped `expr`
        // type (catch arms must agree with it); an arm value is the
        // fallback when `expr` itself does not resolve.
        if let Some(catch_pos) = find_top_level_catch(trimmed) {
            let lhs = trimmed[..catch_pos].trim();
            let tail = trimmed[catch_pos..].trim();
            if let Some(ty) = self.infer_inner(doc, lhs, offset, depth + 1) {
                return Some(unwrap_result_or_option(&ty));
            }
            return self.infer_catch_arm(doc, tail, offset, depth);
        }
        // Trailing `?` (try-propagate): remember it; the unwrapped type is
        // computed below and then `Result`/`Option` layers are peeled.
        let mut had_try = false;
        while let Some(stripped) = trimmed.strip_suffix('?') {
            if stripped.ends_with('?')
                || stripped.ends_with(")")
                || stripped
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            {
                had_try = true;
                trimmed = stripped.trim();
            } else {
                break;
            }
        }
        let ty = self.infer_no_try(doc, trimmed, offset, depth)?;
        if had_try {
            Some(unwrap_result_or_option(&ty))
        } else {
            Some(ty)
        }
    }

    /// Type of the first catch arm's value in a `catch { … }` tail.
    /// Fallback only: arm values are single-line in formatted Blood, so
    /// the first arm's value is the rest of its `=>` line.
    fn infer_catch_arm(
        &self,
        doc: &DocumentState,
        tail: &str,
        offset: usize,
        depth: usize,
    ) -> Option<String> {
        let open = tail.find('{')?;
        let close = matching_delim(tail, open, b'{', b'}')?;
        let inner = &tail[open + 1..close];
        let (_, value) = inner.split_once("=>")?;
        let value = value.lines().next()?.trim().trim_end_matches(',').trim();
        if value.is_empty() {
            return None;
        }
        self.infer_inner(doc, value, offset, depth + 1)
    }

    fn infer_no_try(
        &self,
        doc: &DocumentState,
        trimmed: &str,
        offset: usize,
        depth: usize,
    ) -> Option<String> {
        let trimmed = trimmed
            .strip_prefix("mut ")
            .or_else(|| trimmed.strip_prefix("move "))
            .unwrap_or(trimmed)
            .trim();

        // Locals: explicit/parser-inferred type wins; otherwise infer the RHS
        // and apply the destructuring pattern, if any.
        if let Some(local) = doc.parsed.find_local_at(trimmed, offset) {
            // Placeholder types (`Vec<_>`, `Map<_, _>`) come from the parser's
            // literal shortcut and lose to real RHS inference below; only an
            // explicit annotation is trusted verbatim.
            if let Some(ty) = &local.inferred_type {
                if local.explicit_type.is_some() || !ty.contains('_') {
                    return Some(ty.clone());
                }
            }
            let local = local.clone();
            if local
                .pattern
                .as_deref()
                .is_some_and(|p| p.starts_with("closure:"))
            {
                return self.infer_closure_param(doc, &local, offset, depth + 1);
            }
            let rhs_ty = self.infer_inner(doc, &local.rhs_expr, offset, depth + 1)?;
            return Some(match local.pattern.as_deref() {
                None => rhs_ty,
                Some(p) => self.apply_pattern(doc, p, &rhs_ty, &local.rhs_expr, offset, depth)?,
            });
        }
        // Enclosing function parameters.
        if let Some(enclosing) = doc.parsed.enclosing_fn(offset) {
            if let Some(param) = enclosing.params.iter().find(|p| p.name == trimmed) {
                if !param.ty.is_empty() {
                    return Some(param.ty.clone());
                }
            }
        }
        // Call/index result field access: `f()?.name`, `f().name`, `xs[0].name`.
        // Checked before plain calls, whose head parsing would otherwise
        // swallow the whole expression and return the call's own type
        // (e.g. `Option<Service>` instead of the field's `str`).
        if let Some((base, field)) = trimmed.rsplit_once('.') {
            let field_ok = !field.is_empty()
                && field.chars().all(|c| c.is_alphanumeric() || c == '_')
                && (base.ends_with(')') || base.ends_with('?') || base.ends_with(']'));
            if field_ok {
                if let Some(base_ty) = self.infer_inner(doc, base, offset, depth + 1) {
                    if let Some(ty) = self.field_type_of(&base_ty, field) {
                        return Some(ty);
                    }
                    // Bare zero-arg method: `s.len` for `s.len()`.
                    if let Some(ty) = builtin_zero_arg_return(&base_ty, field) {
                        return Some(ty);
                    }
                }
            }
        }
        // Indexing `recv[idx]` before calls: `join(…)[0..2]` ends in `]`
        // but its first `(` belongs to the receiver call, so call-head
        // parsing would report the receiver's type (`str`) instead of
        // the substring's (`view str`).
        if trimmed.ends_with(']') {
            if let Some(open) = matching_open(trimmed, trimmed.len() - 1, b'[', b']') {
                if let Some(base_ty) = self.infer_inner(doc, &trimmed[..open], offset, depth + 1) {
                    let idx_text = trimmed[open + 1..trimmed.len() - 1].trim();
                    if let Some(elem) = index_element_type(&base_ty, idx_text) {
                        return Some(elem);
                    }
                }
            }
        }
        // Calls before literals: `Map.new<str, Service>()` must use its
        // explicit type arguments, not the `Map<_, _>` literal shortcut.
        if let Some(ty) = self.infer_call(doc, trimmed, offset, depth) {
            return Some(ty);
        }
        if let Some(ty) = infer_literal_type(trimmed) {
            return Some(ty);
        }
        // Operators at the top level.
        if let Some(pos) = find_top_level_op(trimmed, &["??"]) {
            let left = self.infer_inner(doc, &trimmed[..pos], offset, depth + 1)?;
            return Some(unwrap_result_or_option(&left));
        }
        if find_top_level_op(trimmed, &["==", "!=", "<=", ">=", "&&", "||"]).is_some() {
            return Some("bool".to_string());
        }
        if let Some(rest) = trimmed.strip_prefix('!') {
            let _ = rest;
            return Some("bool".to_string());
        }
        if let Some(rest) = trimmed.strip_prefix('-') {
            return self.infer_inner(doc, rest, offset, depth + 1);
        }
        // Bare qualified std constant, e.g. `std.draw.MAX_DEPTH`.
        if !trimmed.contains('(') {
            if let Some(sig) = self.std_sig(trimmed) {
                if let Some(ret) = &sig.return_type {
                    return Some(ret.clone());
                }
            }
        }
        // Field access `a.b`.
        if let Some((base, field)) = trimmed.rsplit_once('.') {
            if !base.is_empty()
                && base
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '<' | '>' | ',' | ' '))
            {
                if let Some(base_ty) = self.infer_inner(doc, base, offset, depth + 1) {
                    if let Some((_, struct_decl)) = self.find_type_decl(&base_ty) {
                        if let Some(f) = struct_decl.fields.iter().find(|f| f.name == field) {
                            return Some(f.ty.clone());
                        }
                    }
                    // Bare zero-arg method: `s.len` for `s.len()`.
                    if let Some(ty) = builtin_zero_arg_return(&base_ty, field) {
                        return Some(ty);
                    }
                }
            }
        }
        if self.find_type_decl(trimmed).is_some() {
            return Some(trimmed.to_string());
        }
        // Arithmetic: type of the left operand (`a + b`, `a * b`, …).
        if let Some(pos) = find_top_level_op(trimmed, &["+", "-", "*", "/", "%", "<"]) {
            let (left, op) = (&trimmed[..pos], &trimmed[pos..]);
            if op != "<" || !left.trim().contains('<') {
                if let Some(ty) = self.infer_inner(doc, left, offset, depth + 1) {
                    if op == "<" {
                        return Some("bool".to_string());
                    }
                    return Some(ty);
                }
            }
        }
        None
    }

    fn apply_pattern(
        &self,
        doc: &DocumentState,
        pattern: &str,
        rhs_ty: &str,
        rhs_expr: &str,
        offset: usize,
        depth: usize,
    ) -> Option<String> {
        match pattern {
            "some" => {
                let args = type_args_of(rhs_ty);
                args.first().cloned()
            }
            "ok" => type_args_of(rhs_ty).first().cloned(),
            "err" => type_args_of(rhs_ty).get(1).cloned(),
            "elem" => match range_bounds(rhs_expr) {
                Some((lo, hi)) => {
                    let lo_ty = infer_literal_type(lo);
                    let hi_ty = infer_literal_type(hi)
                        .or_else(|| self.infer_inner(doc, hi, offset, depth + 1));
                    // Prefer a suffix-typed bound (`0..4u64`) over the i64 default.
                    match (lo_ty, hi_ty) {
                        (Some(a), Some(b)) if a == "i64" && b != "i64" => Some(b),
                        (Some(a), _) => Some(a),
                        (_, b) => b,
                    }
                }
                None => element_type(rhs_ty),
            },
            other => {
                if let Some(field) = other.strip_prefix("field:") {
                    return self.field_type_of(rhs_ty, field).or_else(|| {
                        // Enum variant payload: `Line { a: Point, b: Point }`.
                        let (_, decl) = self.find_type_decl(rhs_ty)?;
                        for v in &decl.variants {
                            if let Some(payload) = &v.payload {
                                for part in crate::stdsig::split_top_level(
                                    payload.trim().trim_start_matches('{').trim_end_matches('}'),
                                ) {
                                    if let Some((n, ty)) = part.split_once(':') {
                                        if n.trim() == field {
                                            return Some(ty.trim().to_string());
                                        }
                                    }
                                }
                            }
                        }
                        None
                    });
                }
                if let Some(idx) = other.strip_prefix("tuple:") {
                    let i: usize = idx.parse().ok()?;
                    let inner = rhs_ty.trim().strip_prefix('(')?.strip_suffix(')')?;
                    return crate::stdsig::split_top_level(inner).get(i).cloned();
                }
                None
            }
        }
    }

    fn field_type_of(&self, base_ty: &str, field: &str) -> Option<String> {
        let (_, decl) = self.find_type_decl(base_ty)?;
        if let Some(f) = decl.fields.iter().find(|f| f.name == field) {
            return Some(f.ty.clone());
        }
        // Enum variant payload fields (`Line { a: Point, … }`).
        for v in &decl.variants {
            if let Some(payload) = &v.payload {
                for part in crate::stdsig::split_top_level(
                    payload.trim().trim_start_matches('{').trim_end_matches('}'),
                ) {
                    if let Some((n, ty)) = part.split_once(':') {
                        if n.trim() == field {
                            return Some(ty.trim().to_string());
                        }
                    }
                }
            }
        }
        None
    }

    fn infer_call(
        &self,
        doc: &DocumentState,
        expr: &str,
        offset: usize,
        depth: usize,
    ) -> Option<String> {
        // Chained call on a computed receiver: `f().len()`,
        // `"hello".len()`, `xs[0].len()`. `parse_call_head` stops at the
        // first `(` and would report the inner call's type (`str` for
        // `join(…).len()`), so peel the trailing method call first and
        // resolve it against the receiver expression's own type.
        if let Some((recv_text, method, margs)) = parse_trailing_method_call(expr) {
            if let Some(recv_ty) = self.infer_inner(doc, &recv_text, offset, depth + 1) {
                return self.infer_method_on_type(&recv_ty, &method, &margs);
            }
        }
        let (head, type_args) = parse_call_head(expr)?;
        let short = head.rsplit('.').next().unwrap_or(&head);

        // Prelude constructors with explicit type arguments.
        match head.as_str() {
            "Vec.new" | "Vec.with_capacity" => {
                return Some(format!(
                    "Vec<{}>",
                    type_args.first().cloned().unwrap_or_else(|| "_".into())
                ));
            }
            "Map.new" => {
                let k = type_args.first().cloned().unwrap_or_else(|| "_".into());
                let v = type_args.get(1).cloned().unwrap_or_else(|| "_".into());
                return Some(format!("Map<{k}, {v}>"));
            }
            "Set.new" => {
                return Some(format!(
                    "Set<{}>",
                    type_args.first().cloned().unwrap_or_else(|| "_".into())
                ));
            }
            "Bytes.new"
            | "Bytes.with_capacity"
            | "std.bytes.Bytes.new"
            | "std.bytes.Bytes.with_capacity" => {
                return Some("std.bytes.Bytes".to_string());
            }
            _ => {}
        }

        // Qualified std function: `std.sys.cwd()`, `std.text.join(…)`, and
        // prelude-rooted spellings (`Vec.push_byte` as a free call).
        let std_candidates = [head.clone(), format!("std.{head}")];
        for cand in &std_candidates {
            if let Some(sig) = self.std_sig(cand) {
                if let Some(ret) = &sig.return_type {
                    let mapping: Vec<(String, String)> = sig
                        .generics
                        .iter()
                        .zip(type_args.iter())
                        .map(|(g, a)| (g.clone(), a.clone()))
                        .collect();
                    return Some(substitute_generics(ret, &mapping));
                }
            }
        }

        // Hand-written std table fallback: covers qualified names the
        // compiler signature table lacks (no `blood` binary, or a name
        // `blood map` spells only inside its namespace, e.g.
        // `std.path.join`). Details look like `fn(a: str) -> str fails { … }`.
        for cand in &std_candidates {
            if let Some(entry) = crate::stdlib::lookup_std_entry(cand) {
                if let Some(ret) = entry.detail.split("->").nth(1) {
                    let mut end = ret.len();
                    for marker in [" fails", " needs"] {
                        if let Some(pos) = ret.find(marker) {
                            end = end.min(pos);
                        }
                    }
                    let ret = ret[..end].trim();
                    if !ret.is_empty() {
                        return Some(ret.to_string());
                    }
                }
            }
        }

        // Workspace function by bare or qualified short name.
        if let Some((_, decl)) = self
            .find_decls_by_name(short, Some(&doc.uri))
            .into_iter()
            .find(|(_, d)| matches!(d.kind, DeclKind::Function))
        {
            if let Some(ret) = &decl.return_type {
                let generics = generic_params_of_signature(&decl.signature);
                let mapping: Vec<(String, String)> = generics
                    .iter()
                    .zip(type_args.iter())
                    .map(|(g, a)| (g.clone(), a.clone()))
                    .collect();
                return Some(substitute_generics(ret, &mapping));
            }
        }

        // Method call `recv.method(…)` (or static `Type.method(…)`).
        let (recv_text, method) = head.rsplit_once('.')?;
        if recv_text.is_empty() || method.is_empty() {
            return None;
        }
        // Static workspace method: `Point.norm(…)` with no receiver value.
        let recv_is_type = self.find_type_decl(recv_text).is_some();
        let recv_ty = if recv_is_type {
            recv_text.to_string()
        } else {
            self.infer_inner(doc, recv_text, offset, depth + 1)?
        };
        self.infer_method_on_type(&recv_ty, method, &type_args)
    }

    /// Return type of `method` on a receiver of known type `recv_ty`:
    /// workspace methods first, then the hand-written builtin table
    /// (the only source for e.g. `str.len`, whose compiler sig is
    /// `std.text.len`), then compiler-harvested std method sigs.
    fn infer_method_on_type(
        &self,
        recv_ty: &str,
        method: &str,
        type_args: &[String],
    ) -> Option<String> {
        let recv_args = type_args_of(recv_ty);
        let recv_base = base_type_name(recv_ty).to_string();

        for (_, decl) in self.find_methods_for_type(recv_ty) {
            if decl.name == method {
                if let Some(ret) = &decl.return_type {
                    let generics = generic_params_of_signature(&decl.signature);
                    let mut mapping: Vec<(String, String)> = generics
                        .iter()
                        .zip(recv_args.iter().chain(type_args.iter()))
                        .map(|(g, a)| (g.clone(), a.clone()))
                        .collect();
                    if mapping.is_empty() {
                        mapping = type_args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| (format!("T{i}"), a.clone()))
                            .collect();
                    }
                    return Some(substitute_generics(ret, &mapping));
                }
            }
        }
        if let Some(ret) = builtin_method_return(recv_ty, method) {
            let mapping = receiver_generic_mapping(&recv_args, type_args);
            return Some(substitute_generics(&ret, &mapping));
        }
        if let Some(sig) = self.std_method_sig(&recv_base, method) {
            if let Some(ret) = &sig.return_type {
                let mut mapping: Vec<(String, String)> = Vec::new();
                for (i, g) in sig.generics.iter().enumerate() {
                    let val = type_args.get(i).or_else(|| recv_args.get(i));
                    if let Some(v) = val {
                        mapping.push((g.clone(), v.clone()));
                    }
                }
                return Some(substitute_generics(ret, &mapping));
            }
        }
        None
    }

    /// Type of a closure parameter: recover the enclosing call from the
    /// token stream, take that argument's expected (closure) type from the
    /// callee's signature with receiver generics substituted, and pick the
    /// parameter at the closure's own index. E.g. for
    /// `xs.filter({ x => x.ok })` with `xs: Vec<Service>`, the expected type
    /// is `(T) -> bool` with `T = Service`, so `x: Service`.
    fn infer_closure_param(
        &self,
        doc: &DocumentState,
        local: &crate::parser::LocalBinding,
        offset: usize,
        depth: usize,
    ) -> Option<String> {
        let param_idx: usize = local
            .pattern
            .as_deref()
            .and_then(|p| p.strip_prefix("closure:"))?
            .parse()
            .ok()?;
        let (head, arg_idx) = closure_call_context(doc, local)?;
        let expected = self.expected_param_type(doc, &head, arg_idx, offset, depth)?;
        closure_param_types(&expected).get(param_idx).cloned()
    }

    fn expected_param_type(
        &self,
        doc: &DocumentState,
        head: &str,
        arg_idx: usize,
        offset: usize,
        depth: usize,
    ) -> Option<String> {
        let synth = format!("{head}()");
        let (name, explicit_args) = parse_call_head(&synth)?;
        let subst = |ty: &str, generics: &[String], recv_args: &[String]| -> String {
            let mapping: Vec<(String, String)> = generics
                .iter()
                .enumerate()
                .filter_map(|(i, g)| {
                    explicit_args
                        .get(i)
                        .or_else(|| recv_args.get(i))
                        .map(|v| (g.clone(), v.clone()))
                })
                .collect();
            substitute_generics(ty, &mapping)
        };

        if let Some((recv_text, method)) = name.rsplit_once('.') {
            // Method call: receiver may be a value or a type name.
            let recv_is_type = self.find_type_decl(recv_text).is_some();
            let recv_ty = if recv_is_type {
                Some(recv_text.to_string())
            } else {
                self.infer_inner(doc, recv_text, offset, depth + 1)
            };
            if let Some(recv_ty) = recv_ty {
                let recv_args = type_args_of(&recv_ty);
                let recv_base = base_type_name(&recv_ty).to_string();
                // Workspace methods.
                for (_, decl) in self.find_methods_for_type(&recv_ty) {
                    if decl.name == method {
                        let params = &decl.params;
                        let off = if !recv_is_type
                            && params
                                .first()
                                .is_some_and(|p| base_type_name(&p.ty) == recv_base)
                        {
                            1
                        } else {
                            0
                        };
                        let ty = params.get(arg_idx + off)?.ty.clone();
                        let generics = generic_params_of_signature(&decl.signature);
                        return Some(subst(&ty, &generics, &recv_args));
                    }
                }
                if !recv_is_type {
                    // Std method signatures (receiver is parameter 0).
                    if let Some(sig) = self.std_method_sig(&recv_base, method) {
                        let params = param_types_of_signature(&sig.signature);
                        let off = if params
                            .first()
                            .is_some_and(|t| base_type_name(t) == recv_base)
                        {
                            1
                        } else {
                            0
                        };
                        let ty = params.get(arg_idx + off)?;
                        return Some(subst(ty, &sig.generics, &recv_args));
                    }
                    // Builtin method docs (self is parameter 0).
                    for m in methods_for_type(&recv_ty) {
                        if m.name == method {
                            let params = param_types_of_signature(m.signature);
                            let has_self = m.signature.contains("self")
                                && params
                                    .first()
                                    .is_some_and(|t| base_type_name(t) == recv_base);
                            let ty = params.get(arg_idx + usize::from(has_self))?;
                            let mapping = receiver_generic_mapping(&recv_args, &explicit_args);
                            return Some(substitute_generics(ty, &mapping));
                        }
                    }
                }
            }
        }

        // Plain function: std signature (fully qualified or prelude-rooted),
        // then workspace declaration by short name.
        let short = name.rsplit('.').next().unwrap_or(&name);
        for cand in [name.clone(), format!("std.{name}")] {
            if let Some(sig) = self.std_sig(&cand) {
                let params = param_types_of_signature(&sig.signature);
                let ty = params.get(arg_idx)?;
                return Some(subst(ty, &sig.generics, &[]));
            }
        }
        if let Some((_, decl)) = self
            .find_decls_by_name(short, Some(&doc.uri))
            .into_iter()
            .find(|(_, d)| matches!(d.kind, DeclKind::Function | DeclKind::Method))
        {
            let ty = decl.params.get(arg_idx)?.ty.clone();
            let generics = generic_params_of_signature(&decl.signature);
            return Some(subst(&ty, &generics, &[]));
        }
        None
    }
}

/// Last substantive line of a block body: blank lines and lines made up
/// only of closing delimiters (a nested block's `}`) are skipped.
fn last_statement_line(block: &str) -> Option<&str> {
    block.lines().rev().find_map(|l| {
        let t = l.trim().trim_end_matches(';').trim();
        if t.is_empty() || t.chars().all(|c| matches!(c, '}' | ')' | ']' | ',')) {
            None
        } else {
            Some(t)
        }
    })
}

/// Byte position of a top-level `catch {` postfix in `expr`, if any.
fn find_top_level_catch(expr: &str) -> Option<usize> {
    let bytes = expr.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth -= 1,
            b'c' if depth == 0
                && expr[i..].starts_with("catch")
                && (i == 0
                    || !(bytes[i - 1] as char).is_alphanumeric() && bytes[i - 1] != b'_')
                && expr[i + 5..].trim_start().starts_with('{') =>
            {
                return Some(i);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

pub fn matching_delim(s: &str, open: usize, open_ch: u8, close_ch: u8) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        if b == open_ch {
            depth += 1;
        } else if b == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn matching_open(s: &str, close: usize, open_ch: u8, close_ch: u8) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    for i in (0..=close).rev() {
        if bytes[i] == close_ch {
            depth += 1;
        } else if bytes[i] == open_ch {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Top-level type arguments of `Vec<Service>` -> `["Service"]`; `()` and
/// non-generic types yield an empty vec.
fn type_args_of(ty: &str) -> Vec<String> {
    let t = ty.trim().strip_prefix("view ").unwrap_or(ty.trim());
    let Some(lt) = t.find('<') else {
        return Vec::new();
    };
    let Some(gt) = matching_delim(t, lt, b'<', b'>') else {
        return Vec::new();
    };
    crate::stdsig::split_top_level(&t[lt + 1..gt])
}

fn base_type_name(ty: &str) -> &str {
    let t = ty.trim().strip_prefix("view ").unwrap_or(ty.trim());
    let t = t.split('<').next().unwrap_or(t).trim();
    t.rsplit('.').next().unwrap_or(t)
}

fn unwrap_result_or_option(ty: &str) -> String {
    let mut cur = ty.trim().to_string();
    loop {
        let base = base_type_name(&cur).to_string();
        if base == "Result" || base == "Option" || base == "std.Result" || base == "std.Option" {
            match type_args_of(&cur).first() {
                Some(inner) => {
                    cur = inner.clone();
                    continue;
                }
                None => return cur,
            }
        }
        return cur;
    }
}

fn element_type(ty: &str) -> Option<String> {
    let base = base_type_name(ty).to_string();
    let args = type_args_of(ty);
    match base.as_str() {
        "Vec" | "Set" => args.first().cloned(),
        "Map" | "OrderedMap" | "SecureMap" => args.first().cloned(),
        _ => {
            if ty.trim().starts_with('[') {
                args.first().cloned()
            } else {
                None
            }
        }
    }
}

fn index_element_type(ty: &str, idx_text: &str) -> Option<String> {
    let is_range = range_bounds(idx_text).is_some();
    let effective = ty.trim().strip_prefix("view ").unwrap_or(ty.trim()).trim();
    let base = base_type_name(ty).to_string();
    // Substring: `s[a..b]` is a `view str`. A single index into a `str`
    // is not valid Blood (`s.byte(i)` is the byte), so it stays unknown.
    if base == "str" {
        return if is_range {
            Some("view str".to_string())
        } else {
            None
        };
    }
    // Slice types `[T]` / `[T; N]`: single index gives `T`, a range
    // gives the slice type back.
    if let Some(inner) = effective
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
    {
        let elem = inner.split(';').next()?.trim().to_string();
        return Some(if is_range { format!("[{elem}]") } else { elem });
    }
    let args = type_args_of(ty);
    match base.as_str() {
        // `v[a..b]` on a `Vec<T>` is a `[T]` slice, not an element.
        "Vec" => {
            let elem = args.first()?.clone();
            Some(if is_range { format!("[{elem}]") } else { elem })
        }
        "Set" => args.first().cloned(),
        "Map" | "OrderedMap" | "SecureMap" => args.get(1).cloned(),
        _ => {
            if effective.starts_with('(') {
                let i: usize = idx_text.parse().ok()?;
                let inner = effective.strip_prefix('(')?.strip_suffix(')')?;
                crate::stdsig::split_top_level(inner).get(i).cloned()
            } else {
                None
            }
        }
    }
}

fn range_bounds(expr: &str) -> Option<(&str, &str)> {
    let pos = find_top_level_op(expr, &["..="])
        .map(|p| (p, 3))
        .or_else(|| find_top_level_op(expr, &[".."]).map(|p| (p, 2)))?;
    Some((expr[..pos.0].trim(), expr[pos.0 + pos.1..].trim()))
}

fn receiver_generic_mapping(recv_args: &[String], explicit: &[String]) -> Vec<(String, String)> {
    let at = |i: usize| explicit.get(i).or_else(|| recv_args.get(i)).cloned();
    let mut out = Vec::new();
    for name in ["T", "K"] {
        if let Some(v) = at(0) {
            out.push((name.to_string(), v));
        }
    }
    for name in ["V", "U", "E"] {
        if let Some(v) = at(1).or_else(|| at(0)) {
            out.push((name.to_string(), v));
        }
    }
    out
}

/// Replace whole-token occurrences of generic parameter names in `ret`.
fn substitute_generics(ret: &str, mapping: &[(String, String)]) -> String {
    if mapping.is_empty() || ret == "()" {
        return ret.to_string();
    }
    let mut out = String::with_capacity(ret.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if token.is_empty() {
            return;
        }
        match mapping.iter().find(|(g, _)| g == token) {
            Some((_, v)) => out.push_str(v),
            None => out.push_str(token),
        }
        token.clear();
    };
    for c in ret.chars() {
        if c.is_alphanumeric() || c == '_' {
            token.push(c);
        } else {
            flush(&mut token, &mut out);
            out.push(c);
        }
    }
    flush(&mut token, &mut out);
    out
}

fn generic_params_of_signature(signature: &str) -> Vec<String> {
    let Some(lt) = signature.find('<') else {
        return Vec::new();
    };
    let Some(gt) = matching_delim(signature, lt, b'<', b'>') else {
        return Vec::new();
    };
    // Only treat it as the callee's own generics when `<` precedes the
    // parameter list (or follows the callee name in `fn name<T>(…)`).
    let head = &signature[..lt];
    if head.contains('(') && !head.trim_end().ends_with('>') {
        return Vec::new();
    }
    crate::stdsig::split_top_level(&signature[lt + 1..gt])
        .iter()
        .filter_map(|p| {
            let name = p
                .split(|c: char| c == ':' || c == '=' || c.is_whitespace())
                .next()
                .unwrap_or("")
                .trim();
            if name.is_empty() {
                None
            } else {
                Some(name.to_string())
            }
        })
        .collect()
}

/// Parse `head<Args>(…)` into `(head, [Args])`. Returns None without a call.
fn parse_call_head(expr: &str) -> Option<(String, Vec<String>)> {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    let mut angle_depth = 0i32;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'<' => angle_depth += 1,
            b'>' => angle_depth -= 1,
            b'(' if angle_depth == 0 => {
                let head = expr[..i].trim();
                // Generics may hang off any dotted segment: trailing
                // (`Vec.new<Service>(…)`), on the type segment
                // (`std.Map<i32, i32>.new(…)`), or on the callee.
                // Normalize each segment to its bare name and collect all
                // type argument groups in order.
                let mut name_parts: Vec<String> = Vec::new();
                let mut args: Vec<String> = Vec::new();
                for seg in split_dotted_segments(head) {
                    match seg.find('<') {
                        Some(lt) if matching_delim(seg, lt, b'<', b'>') == Some(seg.len() - 1) => {
                            args.extend(crate::stdsig::split_top_level(
                                &seg[lt + 1..seg.len() - 1],
                            ));
                            name_parts.push(seg[..lt].trim().to_string());
                        }
                        _ => name_parts.push(seg.trim().to_string()),
                    }
                }
                let name = name_parts.join(".");
                if name.is_empty()
                    || !name
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
                {
                    return None;
                }
                return Some((name, args));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Split a trailing chained method call `recv.method<…>(…)` into
/// `(recv, method, type_args)`. Only computed receivers qualify: ones
/// containing a call, a string literal, or an index - plain `a.b()`
/// keeps the existing head-based path. The final call's closing paren
/// must end the expression.
fn parse_trailing_method_call(expr: &str) -> Option<(String, String, Vec<String>)> {
    let expr = expr.trim();
    let close = expr.len().checked_sub(1)?;
    if !expr.ends_with(')') {
        return None;
    }
    let open = matching_open(expr, close, b'(', b')')?;
    // Method name (and optional `<…>` type args) immediately before `(`.
    let (name_end, type_args) = if expr[..open].ends_with('>') {
        let lt = matching_open(&expr[..open], open - 1, b'<', b'>')?;
        let args = crate::stdsig::split_top_level(&expr[lt + 1..open - 1]);
        (lt, args)
    } else {
        (open, Vec::new())
    };
    let name_start = expr[..name_end]
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
        .map(|i| i + 1)
        .unwrap_or(0);
    let method = &expr[name_start..name_end];
    if method.is_empty()
        || !method
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
    {
        return None;
    }
    // The `.` before the name must sit at delimiter depth 0.
    let dot = name_start.checked_sub(1)?;
    if expr.as_bytes()[dot] != b'.' || !at_top_level(&expr[..dot]) {
        return None;
    }
    let recv = expr[..dot].trim();
    if recv.is_empty() {
        return None;
    }
    let computed = recv.contains('(')
        || recv.starts_with('"')
        || recv.starts_with("r\"")
        || recv.starts_with("r#\"")
        || recv.ends_with(']');
    if !computed {
        return None;
    }
    Some((recv.to_string(), method.to_string(), type_args))
}

/// Whether the end of `s` is at delimiter depth 0 (string literals,
/// `()`, `{}`, `[]` skipped/counted).
fn at_top_level(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    depth == 0
}

/// Return type of a hand-table builtin method signature
/// (`fn(self: str) -> u64 fails { … }` -> `u64`), with receiver generics
/// still unsubstituted. The arrow is the first `->` at depth 0, so a
/// closure parameter type (`(T) -> bool`) is not mistaken for it.
fn builtin_method_return(ty: &str, method: &str) -> Option<String> {
    let m = methods_for_type(ty)
        .into_iter()
        .find(|m| m.name == method)?;
    return_type_of_signature(m.signature)
}

/// As `builtin_method_return`, but only for zero-argument methods
/// (`len`, `is_empty`, `clone`), which Blood also accepts spelled
/// without parentheses (`s.len`).
fn builtin_zero_arg_return(ty: &str, method: &str) -> Option<String> {
    let m = methods_for_type(ty)
        .into_iter()
        .find(|m| m.name == method)?;
    let open = m.signature.find('(')?;
    let close = matching_delim(m.signature, open, b'(', b')')?;
    let params = crate::stdsig::split_top_level(&m.signature[open + 1..close]);
    if params.len() == 1 && params[0].contains("self") {
        return_type_of_signature(m.signature)
    } else {
        None
    }
}

fn return_type_of_signature(signature: &str) -> Option<String> {
    let bytes = signature.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        match bytes[i] {
            b'(' | b'{' | b'[' | b'<' => depth += 1,
            b')' | b'}' | b']' | b'>' => depth -= 1,
            b'-' if depth == 0 && bytes[i + 1] == b'>' => {
                let ret = signature[i + 2..].trim();
                let mut end = ret.len();
                for marker in [" fails", " needs"] {
                    if let Some(pos) = ret.find(marker) {
                        end = end.min(pos);
                    }
                }
                let ret = ret[..end].trim();
                return if ret.is_empty() {
                    None
                } else {
                    Some(ret.to_string())
                };
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Split a dotted head on `.` at angle-bracket depth 0, so generic
/// arguments containing dots (`Map<std.k, V>`) stay in one segment.
fn split_dotted_segments(head: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, &b) in head.as_bytes().iter().enumerate() {
        match b {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b'.' if depth == 0 => {
                out.push(&head[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&head[start..]);
    out
}

/// Find the first top-level occurrence of any operator in `ops`, skipping
/// string literals/interpolations and nested `(){}[]`.
fn find_top_level_op(expr: &str, ops: &[&str]) -> Option<usize> {
    let bytes = expr.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth -= 1,
            _ => {
                if depth == 0 {
                    for op in ops {
                        if expr[i..].starts_with(op) {
                            return Some(i);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Base type name for receiver lookups: `std.bytes.Bytes` -> `Bytes`,
/// `Vec<Service>` -> `Vec`, `view str` -> `str`.
pub fn receiver_base_name(ty: &str) -> String {
    base_type_name(ty).to_string()
}

/// Parameter types of a signature string, in order (`fn f(a: T, b: U)` ->
/// `["T", "U"]`). The receiver/self parameter, when present, is included.
fn param_types_of_signature(signature: &str) -> Vec<String> {
    let Some(open) = signature.find('(') else {
        return Vec::new();
    };
    let Some(close) = matching_delim(signature, open, b'(', b')') else {
        return Vec::new();
    };
    crate::stdsig::split_top_level(&signature[open + 1..close])
        .iter()
        .filter_map(|p| {
            let p = p.trim();
            let p = p
                .strip_prefix("mut ")
                .or_else(|| p.strip_prefix("move "))
                .unwrap_or(p)
                .trim();
            match p.split_once(':') {
                Some((_, ty)) => Some(ty.trim().to_string()),
                None => {
                    if p.is_empty() {
                        None
                    } else {
                        Some(p.to_string())
                    }
                }
            }
        })
        .collect()
}

/// Closure parameter types of a closure *type* string: `(T) -> bool` and
/// `|T| -> U` yield `["T"]`, `(A, B) -> R` yields `["A", "B"]`, a bare
/// `A -> B` yields `["A"]`, `fn(A) -> B` yields `["A"]`.
fn closure_param_types(ty: &str) -> Vec<String> {
    let t = ty.trim();
    let inner = if t.starts_with("fn(") {
        match matching_delim(t, 2, b'(', b')') {
            Some(end) => &t[3..end],
            None => return Vec::new(),
        }
    } else if let Some(open) = t.strip_prefix('(').map(|_| 0usize) {
        match matching_delim(t, open, b'(', b')') {
            Some(end) => &t[1..end],
            None => return Vec::new(),
        }
    } else if let Some(rest) = t.strip_prefix('|') {
        match rest.find('|') {
            Some(end) => &rest[..end],
            None => return Vec::new(),
        }
    } else if let Some(pos) = find_top_level_op(t, &["->"]) {
        return vec![t[..pos].trim().to_string()];
    } else {
        return Vec::new();
    };
    let _ = inner;
    crate::stdsig::split_top_level(inner)
        .iter()
        .map(|p| {
            let p = p.trim();
            let p = p
                .strip_prefix("mut ")
                .or_else(|| p.strip_prefix("move "))
                .unwrap_or(p)
                .trim();
            // Named parameter in a type position (`x: T`): keep the type.
            // Guard: only when the prefix is a bare lowercase identifier, so
            // qualified/generic types (`std.Vec<T>`, `[u8]`) stay intact.
            match p.split_once(':') {
                Some((name, ty))
                    if !name.is_empty()
                        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
                        && name
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_lowercase() || c == '_') =>
                {
                    ty.trim().to_string()
                }
                _ => p.to_string(),
            }
        })
        .filter(|p| !p.is_empty())
        .collect()
}

/// Recover `(callee_head, arg_index)` for the call a closure literal at
/// `local.start` (its `{` or `|` token) belongs to, by scanning tokens
/// backwards. Handles `f({ x => … })`, `f(a, { x => … })`, trailing
/// `xs.filter { x => … }`, and trailing-after-parens `f(1) { x => … }`.
fn closure_call_context(
    doc: &DocumentState,
    local: &crate::parser::LocalBinding,
) -> Option<(String, usize)> {
    let toks = &doc.parsed.tokens;
    let sig: Vec<usize> = toks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.kind != crate::parser::TokenKind::Comment)
        .map(|(i, _)| i)
        .collect();
    let pos = sig.iter().position(|&ti| toks[ti].start == local.start)?;
    if pos == 0 {
        return None;
    }
    let tok_at = |p: usize| &toks[sig[p]];
    let prev_text = tok_at(pos - 1).text.as_str();

    // Matching '(' for the ')' at sig position `from` (inclusive scan).
    let matching_open = |from: usize| -> Option<usize> {
        let mut depth = 0i32;
        let mut p = from;
        loop {
            match tok_at(p).text.as_str() {
                ")" => depth += 1,
                "(" => {
                    if depth == 0 {
                        return Some(p);
                    }
                    depth -= 1;
                }
                _ => {}
            }
            if p == 0 {
                return None;
            }
            p -= 1;
        }
    };
    // Callee head ending at sig position `end` (walk back dots/generics).
    let head_before = |end: usize| -> Option<String> {
        let mut e = end;
        loop {
            if tok_at(e).text == ">" {
                let mut depth = 0i32;
                let mut p = e;
                loop {
                    match tok_at(p).text.as_str() {
                        ">" => depth += 1,
                        "<" => {
                            if depth == 1 {
                                if p == 0 {
                                    return None;
                                }
                                e = p - 1;
                                break;
                            }
                            depth -= 1;
                        }
                        _ => {}
                    }
                    if p == 0 {
                        return None;
                    }
                    p -= 1;
                }
                continue;
            }
            if e >= 2 && tok_at(e - 1).text == "." {
                e -= 2;
                continue;
            }
            break;
        }
        Some(doc.text[toks[sig[e]].start..toks[sig[end]].end].to_string())
    };
    let commas_between = |from: usize, to: usize| -> usize {
        let mut n = 0usize;
        let (mut dp, mut db, mut dk, mut da) = (0i32, 0i32, 0i32, 0i32);
        for p in from..to {
            match tok_at(p).text.as_str() {
                "(" | "{" | "[" | "<" => match tok_at(p).text.as_str() {
                    "(" => dp += 1,
                    "{" => db += 1,
                    "[" => dk += 1,
                    _ => da += 1,
                },
                ")" => dp -= 1,
                "}" => db -= 1,
                "]" => dk -= 1,
                ">" => da -= 1,
                "," if dp == 0 && db == 0 && dk == 0 && da == 0 => n += 1,
                _ => {}
            }
        }
        n
    };

    match prev_text {
        ")" => {
            let open = matching_open(pos - 1)?;
            if open == 0 {
                return None;
            }
            let head = head_before(open - 1)?;
            let has_args = open < pos - 1;
            let arg_idx = if has_args && sig[open] < sig[pos - 1] {
                commas_between(open + 1, pos - 1) + 1
            } else {
                0
            };
            Some((head, arg_idx))
        }
        "(" | "," => {
            // Nearest unmatched '(' scanning backwards over (){}[].
            let (mut dp, mut db, mut dk) = (0i32, 0i32, 0i32);
            let mut p = pos - 1;
            let open = loop {
                match tok_at(p).text.as_str() {
                    ")" => dp += 1,
                    "}" => db += 1,
                    "]" => dk += 1,
                    "(" => {
                        if dp == 0 && db == 0 && dk == 0 {
                            break p;
                        }
                        dp -= 1;
                    }
                    "{" => {
                        if dp == 0 && db == 0 && dk == 0 {
                            return None;
                        }
                        db -= 1;
                    }
                    "[" => {
                        if dp == 0 && db == 0 && dk == 0 {
                            return None;
                        }
                        dk -= 1;
                    }
                    _ => {}
                }
                if p == 0 {
                    return None;
                }
                p -= 1;
            };
            if open == 0 {
                return None;
            }
            let head = head_before(open - 1)?;
            let arg_idx = if prev_text == "(" {
                0
            } else {
                commas_between(open + 1, pos)
            };
            Some((head, arg_idx))
        }
        ">" => {
            let head = head_before(pos - 1)?;
            Some((head, 0))
        }
        _ if tok_at(pos - 1).kind == crate::parser::TokenKind::Ident
            || tok_at(pos - 1).kind == crate::parser::TokenKind::RawIdent =>
        {
            let head = head_before(pos - 1)?;
            Some((head, 0))
        }
        _ => None,
    }
}

pub fn strip_generic_and_view(ty: &str) -> &str {
    let t = ty.trim();
    let t = t.strip_prefix("view ").unwrap_or(t).trim();
    t.split('<').next().unwrap_or(t).trim()
}

pub fn extract_callee_name(expr: &str) -> Option<String> {
    let paren = expr.find('(')?;
    let head = expr[..paren].trim();
    let head = head.split('<').next().unwrap_or(head).trim();
    let name = head.rsplit('.').next().unwrap_or(head).trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stdsig::{parse_map_sig_output, parse_service_show_output};

    const SERVICE_SHOW: &str = r#"// std.sys.Fs  std/sys/fs.blood
  4 | pub shareable service std.sys.Fs default std.sys.SystemFs {
  9 |     fn read_text(path: str) -> str fails { std.sys.IoError, std.Malformed };
 37 |     fn exists(path: str) -> bool fails { std.sys.IoError };
 38 | }
"#;

    // Signature lines copied verbatim from Blood 0.0.19 `blood map --sig 'std.*'`.
    const SIGS: &str = r#"std/sys/fs/stat.blood:
  pub fn std.sys.cwd() -> str needs { std.sys.FsSys } fails { std.sys.IoError }
  pub fn std.num.parse_u64(s: str) -> u64 fails { std.Malformed }
  pub fn std.Map.get_cloned<K: std.Eq + std.Hash, V: std.Clone>(m: std.Map<K, V>, k: K) -> std.Option<V>
  pub fn std.Map.new<K, V>() -> std.Map<K, V>
  pub fn std.Vec.filter<T: std.Clone>(v: std.Vec<T>, keep: (T) -> bool) -> std.Vec<T>
std/path/posix.blood:
  pub fn join(base: str, child: str) -> str
  pub fn parent(p: str) -> str fails { NotFound }
std/path.blood:
  pub fn normalize(p: str) -> str
"#;

    const SRC: &str = r#"namespace demo

pub struct Service {
    pub name: str,
    pub label: str,
    pub port: u64,
}

pub fn services() -> Vec<Service> {
    Vec.new<Service>()
}

pub fn apply(f: (Service) -> bool) -> bool {
    true
}

pub fn greet(name: str) -> u64 {
    name.len()
}

pub fn main() needs { std.sys.Stdio, std.sys.FsSys } fails { std.sys.IoError } {
    let cwd = std.sys.cwd()?
    let exists = std.sys.Fs.exists("x")?
    let header = "cwd ${cwd}"
    let n = std.num.parse_u64("42")?
    let m = Map.new<str, Service>()
    let mm = std.Map<i32, i32>.new()
    let fetched_name = m.get_cloned("x")?.name
    let svc = m.get_cloned("x")?
    let opt = m.get_cloned("x")
    let .Some(unwrapped) = opt
    let v = Vec.new<Service>()
    let count = v.len()
    let first = v[0]
    let first_name = v[0].name
    let pair = (1, "x")
    let (pa, pb) = pair
    for s in services() {
        let nm = s.name
    }
    for i in 0..4u64 {
        let j = i
    }
    let filt = v.filter({ y => y.port })
    let filt2 = v.filter { z => z.name }
    let filt3 = v.filter(|q| q.name)
    let ok = apply({ w => w.port })
    let joined = std.path.join(cwd, "x")
    let parent = std.path.parent(joined)?
    let data = try {
        std.sys.Fs.read_text(cwd)?
    } catch {
        std.sys.IoError { .. } => cwd
    }
    let parsed = std.num.parse_u64("42") catch { std.Malformed { .. } => 7u64 }
    let inlined = try { std.sys.Fs.read_text(cwd)? } catch { std.sys.IoError { .. } => cwd }
    let literal_len = "hello".len()
    let cwd_len = cwd.len()
    let header_len = header.len()
    let joined_len = std.path.join(cwd, "x").len()
    let trimmed_len = header.trim().len()
    let svc_len = svc.name.len()
    let bare_len = cwd.len
    let sub = cwd[0..2]
    let sub_head = header[0..header_len]
    let sub_join = std.path.join(cwd, "x")[0..2]
    let vec_slice = v[0..2]
}
"#;

    fn infer(expr: &str, needle: &str) -> Option<String> {
        let ws = Workspace::new();
        let mut table = parse_map_sig_output(SIGS);
        parse_service_show_output(SERVICE_SHOW, &mut table);
        ws.set_std_sigs(table);
        let uri = Url::parse("file:///tmp/demo.blood").unwrap();
        ws.open_doc(uri.clone(), SRC.to_string(), 1);
        let doc = ws.get(&uri).unwrap();
        let offset = SRC.find(needle).expect("needle");
        ws.infer_expr_type(&doc, expr, offset)
    }

    #[test]
    fn infers_stdlib_calls_and_try_unwrap() {
        assert_eq!(infer("mm", "let mm").as_deref(), Some("std.Map<i32, i32>"));
        assert_eq!(infer("cwd", "let cwd").as_deref(), Some("str"));
        assert_eq!(infer("exists", "let exists").as_deref(), Some("bool"));
        assert_eq!(infer("n", "let n").as_deref(), Some("u64"));
    }

    #[test]
    fn infers_generic_method_calls() {
        assert_eq!(infer("svc", "let svc").as_deref(), Some("Service"));
        assert_eq!(infer("count", "let count").as_deref(), Some("u64"));
        assert_eq!(infer("first", "let first").as_deref(), Some("Service"));
        assert_eq!(
            infer("fetched_name", "let fetched_name").as_deref(),
            Some("str")
        );
        assert_eq!(
            infer("first_name", "let first_name").as_deref(),
            Some("str")
        );
    }

    #[test]
    fn infers_patterns_and_loop_variables() {
        assert_eq!(
            infer("unwrapped", "let .Some(unwrapped)").as_deref(),
            Some("Service")
        );
        assert_eq!(infer("pa", "let (pa").as_deref(), Some("i64"));
        assert_eq!(infer("pb", "let (pa").as_deref(), Some("str"));
        assert_eq!(infer("s", "for s in").as_deref(), Some("Service"));
        assert_eq!(infer("s.name", "let nm").as_deref(), Some("str"));
        assert_eq!(infer("nm", "let nm").as_deref(), Some("str"));
        assert_eq!(infer("i", "for i in").as_deref(), Some("u64"));
        assert_eq!(infer("j", "let j").as_deref(), Some("u64"));
    }

    #[test]
    fn infers_path_join_and_try_catch_values() {
        // `std.path.join` is spelled bare `join` by `blood map` (it lives
        // in `namespace std.path;`), so it only resolves if the short
        // signature was qualified from its file header.
        assert_eq!(infer("joined", "let joined").as_deref(), Some("str"));
        assert_eq!(infer("parent", "let parent").as_deref(), Some("str"));
        assert_eq!(
            infer("std.path.join(cwd, \"x\")", "let joined").as_deref(),
            Some("str")
        );
        // Multi-line `try { … } catch { … }` assigned to a value: the
        // RHS spans lines, and the type comes from the try body.
        assert_eq!(infer("data", "let data").as_deref(), Some("str"));
        // Postfix `expr catch { … }` unwraps like `?`.
        assert_eq!(infer("parsed", "let parsed").as_deref(), Some("u64"));
        // Single-line `try { … } catch { … }`.
        assert_eq!(infer("inlined", "let inlined").as_deref(), Some("str"));
    }

    #[test]
    fn infers_str_len_for_variables() {
        // `.len()` on a `str` is `std.text.len` (an intrinsic whose
        // receiver segment is `text`, not `str`), so only the
        // hand-written `str` method table resolves it - every receiver
        // shape that itself resolves to `str` must reach that table.
        let results: Vec<(String, Option<String>)> = [
            "literal_len",
            "cwd_len",
            "header_len",
            "joined_len",
            "trimmed_len",
            "svc_len",
            "bare_len",
        ]
        .iter()
        .map(|name| {
            let needle = format!("let {name}");
            ((*name).to_string(), infer(name, &needle))
        })
        .collect();
        for (name, ty) in &results {
            assert_eq!(ty.as_deref(), Some("u64"), "{name}: {results:?}");
        }
        assert_eq!(
            infer("name", "name.len()").as_deref(),
            Some("str"),
            "str parameter"
        );
    }

    #[test]
    fn infers_substring_and_slice_types() {
        // `s[a..b]` is a `view str` (Blood law), whatever shape the
        // string receiver has; a `Vec` range is a slice, not an element.
        for (name, expected) in [
            ("sub", "view str"),
            ("sub_head", "view str"),
            ("sub_join", "view str"),
            ("vec_slice", "[Service]"),
        ] {
            let needle = format!("let {name} =");
            assert_eq!(infer(name, &needle).as_deref(), Some(expected), "{name}");
        }
        assert_eq!(infer("cwd[0..2]", "let sub =").as_deref(), Some("view str"));
    }

    #[test]
    fn infers_closure_parameters_from_expected_types() {
        assert_eq!(infer("y", "{ y =>").as_deref(), Some("Service"));
        assert_eq!(infer("z", "{ z =>").as_deref(), Some("Service"));
        assert_eq!(infer("q", "|q|").as_deref(), Some("Service"));
        assert_eq!(infer("w", "{ w =>").as_deref(), Some("Service"));
    }
}
