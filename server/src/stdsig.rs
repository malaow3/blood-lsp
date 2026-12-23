//! Standard-library signatures harvested from the compiler itself.
//!
//! The hybrid server's local inference (hover for locals, inlay type hints)
//! cannot ask upstream `blood lsp` for a local's type: upstream returns null
//! for locals, fields, and qualified std calls. So we load the real
//! signatures once per session by running `blood map --sig 'std.*'` with the
//! configured `--blood-bin` and parsing the `pub fn std.…` / `pub const std.…`
//! lines. When no compiler binary is available the table stays empty and
//! inference falls back to the hand-written tables in `stdlib` and to
//! workspace declarations - degraded, never wrong-by-invention.

use std::collections::HashMap;
use std::process::Command;

#[derive(Debug, Clone)]
pub struct StdSig {
    /// Full dotted path, e.g. `std.sys.cwd`, `std.bytes.Bytes.push_u64`.
    pub path: String,
    /// Whole signature line, whitespace-collapsed.
    pub signature: String,
    /// Declared return type after `->`, or `Some("()")` for unit functions,
    /// or the declared type for constants.
    pub return_type: Option<String>,
    /// Generic parameter names in declaration order (`<K, V>` -> `["K", "V"]`).
    pub generics: Vec<String>,
    /// For method-style entries (`std.Vec.push_byte(mut v: Vec<u8>, …)`), the
    /// base type name of the receiver parameter (`Vec`).
    pub receiver_base: Option<String>,
    /// Short method name for method-style entries.
    pub method_name: Option<String>,
}

#[derive(Debug, Default)]
pub struct StdSigTable {
    by_path: HashMap<String, StdSig>,
    /// `(receiver_base, method)` -> path, for `recv.method()` resolution.
    by_method: HashMap<(String, String), String>,
}

impl StdSigTable {
    pub fn len(&self) -> usize {
        self.by_path.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_path.is_empty()
    }

    pub fn get(&self, path: &str) -> Option<&StdSig> {
        self.by_path.get(path)
    }

    pub fn get_method(&self, receiver_base: &str, method: &str) -> Option<&StdSig> {
        let path = self
            .by_method
            .get(&(receiver_base.to_string(), method.to_string()))?;
        self.by_path.get(path)
    }

    /// All method-style sigs whose receiver base type is `receiver_base`,
    /// sorted by method name for deterministic completion lists.
    pub fn methods_for_receiver(&self, receiver_base: &str) -> Vec<&StdSig> {
        let mut out: Vec<&StdSig> = self
            .by_method
            .iter()
            .filter(|((base, _), _)| base == receiver_base)
            .filter_map(|(_, path)| self.by_path.get(path))
            .collect();
        out.sort_by(|a, b| a.method_name.cmp(&b.method_name));
        out
    }

    /// Direct children of `prefix` in the harvested std signature table:
    /// leaf entries (`prefix.name`) carry `Some(sig)` and intermediate
    /// namespaces/types (`prefix.Sub.…`) carry `None`.
    ///
    /// Also checks `std.<prefix>` when `prefix` does not start with
    /// `std.`, so prelude-rooted spellings like `Vec.` or `Map.` find
    /// compiler methods. Sorted by label for deterministic completions.
    pub fn children_of(&self, prefix: &str) -> Vec<(String, Option<&StdSig>)> {
        let mut prefixes = vec![format!("{prefix}.")];
        if !prefix.starts_with("std.") && prefix != "std" {
            prefixes.push(format!("std.{prefix}."));
        }
        let mut leaves: HashMap<String, &StdSig> = HashMap::new();
        let mut groups: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (path, sig) in &self.by_path {
            for want in &prefixes {
                if let Some(rest) = path.strip_prefix(want.as_str()) {
                    if let Some((seg, _)) = rest.split_once('.') {
                        if !seg.is_empty() {
                            groups.insert(seg.to_string());
                        }
                    } else if !rest.is_empty() {
                        leaves.entry(rest.to_string()).or_insert(sig);
                    }
                    break;
                }
            }
        }
        // If a segment is both a leaf and a group prefix, prefer the leaf
        // entry (its signature is richer than a bare module item).
        let mut out: Vec<(String, Option<&StdSig>)> = Vec::new();
        for (label, sig) in leaves {
            groups.remove(&label);
            out.push((label, Some(sig)));
        }
        for label in groups {
            out.push((label, None));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn insert(&mut self, sig: StdSig) {
        if let (Some(base), Some(method)) = (&sig.receiver_base, &sig.method_name) {
            self.by_method
                .insert((base.clone(), method.clone()), sig.path.clone());
        }
        self.by_path.insert(sig.path.clone(), sig);
    }

    /// Insert only when the path is still free. Used for names qualified
    /// from a `blood map` file header (see `parse_map_sig_output`): a
    /// derived alias must never shadow a signature spelled out in full.
    fn insert_if_absent(&mut self, sig: StdSig) {
        if !self.by_path.contains_key(&sig.path) {
            self.insert(sig);
        }
    }
}

/// Load signatures by running `blood map --sig 'std.*'`.
///
/// `blood map` refuses to run outside a Blood package, and the workspace
/// root may not be one (single-file sessions, temp dirs in tests), so the
/// command runs in a synthetic minimal package created under the system
/// temp dir and removed afterwards. Best-effort: any failure (no binary,
/// non-zero exit) yields an empty table.
pub fn load_std_sigs(blood_bin: &str) -> StdSigTable {
    let dir = std::env::temp_dir().join(format!("blood-lsp-std-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err()
        || std::fs::write(
            dir.join("package.blood"),
            "Package {\n    name: \"blood_lsp_std\"\n    version: \"0.1.0\"\n    entry: \"blood_lsp_std.main\"\n}\n",
        )
        .is_err()
        || std::fs::write(dir.join("main.blood"), "namespace blood_lsp_std\n\npub fn main() {}\n")
            .is_err()
    {
        tracing::debug!("std signature load: synthetic package setup failed");
        return StdSigTable::default();
    }
    let mut cmd = Command::new(blood_bin);
    cmd.args(["map", "--sig", "std.*"])
        .stdin(std::process::Stdio::null())
        .current_dir(&dir);
    let output = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            tracing::debug!(%blood_bin, error = %e, "std signature load: spawn failed");
            let _ = std::fs::remove_dir_all(&dir);
            return StdSigTable::default();
        }
    };
    if !output.status.success() {
        tracing::debug!(status = %output.status, "std signature load: blood map failed");
        let _ = std::fs::remove_dir_all(&dir);
        return StdSigTable::default();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut table = parse_map_sig_output(&text);

    // Service *interface* methods (`std.sys.Fs.exists`, …) never appear in
    // `blood map` output - only layer implementations do. Harvest them from
    // `blood show <service>…` (one invocation for every service the map
    // lists) while the synthetic package still exists, and merge them in.
    let services = service_paths_from_map(&text);
    if !services.is_empty() {
        let mut show = Command::new(blood_bin);
        show.arg("show")
            .args(&services)
            .stdin(std::process::Stdio::null())
            .current_dir(&dir);
        match show.output() {
            // `blood show` prints every resolved definition to stderr and
            // exits 2 when *any* symbol is unknown, so parse both streams
            // regardless of status; unresolved names simply yield nothing.
            Ok(out) => {
                if !out.status.success() {
                    tracing::debug!(status = %out.status, "std signature load: blood show services partial");
                }
                let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
                combined.push_str(&String::from_utf8_lossy(&out.stderr));
                parse_service_show_output(&combined, &mut table);
            }
            Err(e) => {
                tracing::debug!(error = %e, "std signature load: blood show spawn failed");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    tracing::info!(entries = table.len(), "std signature table loaded");
    table
}

/// Service paths declared in `blood map --sig` output, e.g. `std.sys.Fs`.
fn service_paths_from_map(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if let Some(pos) = tokens.iter().position(|t| *t == "service") {
            if let Some(path) = tokens.get(pos + 1) {
                let path = path.trim_end_matches([':', ',', '{']);
                // Map output spells keyword segments raw (`std.r#test.…`);
                // `blood show` wants the plain segment (`std.test.…`).
                let path = path
                    .split('.')
                    .map(|seg| seg.strip_prefix("r#").unwrap_or(seg))
                    .collect::<Vec<_>>()
                    .join(".");
                if path.starts_with("std.") && !out.iter().any(|p| p == &path) {
                    out.push(path);
                }
            }
        }
    }
    out
}

fn strip_show_line_number(line: &str) -> &str {
    let trimmed = line.trim_start();
    if let Some((num, rest)) = trimmed.split_once('|') {
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit() || c == ' ') {
            return rest.trim_start();
        }
    }
    trimmed
}

/// Parse `blood show <service>…` output (numbered source lines) and insert
/// every service method as `std.…Service.method`. Default-method bodies and
/// extern bindings (`= "symbol"`) are stripped from the stored signature.
pub fn parse_service_show_output(text: &str, table: &mut StdSigTable) {
    let mut current: Option<String> = None;
    let mut depth = 0i32;
    for raw in text.lines() {
        let code = strip_show_line_number(raw).trim();
        if current.is_none() {
            let tokens: Vec<&str> = code.split_whitespace().collect();
            if let Some(pos) = tokens.iter().position(|t| *t == "service") {
                if let Some(path) = tokens.get(pos + 1) {
                    let path = path.trim_end_matches([':', ',', '{']);
                    if path.starts_with("std.") {
                        depth = brace_delta(code);
                        current = Some(path.to_string());
                        continue;
                    }
                }
            }
            continue;
        }
        let service = current.clone().unwrap();
        if let Some(rest) = code.strip_prefix("fn ") {
            if let Some(sig) = parse_service_method(&service, rest, code) {
                table.insert(sig);
            }
        }
        depth += brace_delta(code);
        if depth <= 0 {
            current = None;
        }
    }
}

fn brace_delta(s: &str) -> i32 {
    s.chars().fold(0, |acc, c| match c {
        '{' => acc + 1,
        '}' => acc - 1,
        _ => acc,
    })
}

fn parse_service_method(service: &str, rest: &str, line: &str) -> Option<StdSig> {
    let paren = rest.find('(')?;
    let name_part = rest[..paren].trim();
    let (name, generics) = match name_part.find('<') {
        Some(lt) => {
            let name = name_part[..lt].trim().to_string();
            let end = matching_end(name_part, lt, b'<', b'>')?;
            let inner = &name_part[lt + 1..end];
            let generics = split_top_level(inner)
                .iter()
                .filter_map(|p| {
                    let n = p
                        .split(|c: char| c == ':' || c == '=' || c.is_whitespace())
                        .next()
                        .unwrap_or("")
                        .trim();
                    if n.is_empty() {
                        None
                    } else {
                        Some(n.to_string())
                    }
                })
                .collect();
            (name, generics)
        }
        None => (name_part.to_string(), Vec::new()),
    };
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let close = matching_end(rest, paren, b'(', b')')?;
    // Signature portion ends at a default-method body `{…}`, an extern
    // binding `= "symbol"`, or the trailing `;`.
    let after_full = &rest[close + 1..];
    let body_at = find_body_brace(after_full).unwrap_or(after_full.len());
    let mut after = after_full[..body_at].trim().trim_end_matches(';').trim();
    if let Some(eq) = after.find(" =") {
        after = after[..eq].trim();
    }
    let return_type = extract_return_type(after);
    // Stored signature: the method line without its body/binding tail.
    // `line` is `fn ` + `rest`, and `rest` is `name(params)after_full…`, so
    // offsets in `after_full` shift by `3 + close + 1` in `line`.
    let mut cut = body_at;
    if let Some(eq) = after_full[..body_at].find(" =") {
        cut = cut.min(eq);
    }
    let sig_end = (3 + close + 1 + cut).min(line.len());
    let signature = collapse_ws(line[..sig_end].trim().trim_end_matches(';'));
    Some(StdSig {
        path: format!("{service}.{name}"),
        signature,
        return_type,
        generics,
        // Service methods are not receiver-typed values; do not index them
        // as methods of the service name.
        receiver_base: None,
        method_name: None,
    })
}

/// Offset of a default-method body brace in the text after `)`: the first
/// top-level `{` that does not belong to a `needs {…}`/`fails {…}` clause.
fn find_body_brace(after: &str) -> Option<usize> {
    let bytes = after.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &after[i..];
        if rest.starts_with("needs") || rest.starts_with("fails") {
            if let Some(open) = rest.find('{') {
                if let Some(end) = matching_end(rest, open, b'{', b'}') {
                    i += end + 1;
                    continue;
                }
            }
        }
        if bytes[i] == b'{' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Parse `blood map --sig` output. Lines look like:
///
/// ```text
/// std/sys/fs/stat.blood:
///   pub fn std.sys.cwd() -> str needs { std.sys.FsSys } fails { std.sys.IoError }
///   pub fn std.Map.union_with<K: std.Eq + std.Hash, V>(move a: Map<K, V>, move b: Map<K, V>) -> Map<K, V>
///   pub const std.draw.MAX_DEPTH: u64
/// ```
pub fn parse_map_sig_output(text: &str) -> StdSigTable {
    let mut table = StdSigTable::default();
    let mut current_file: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        // File headers (`std/path/posix.blood:`) group the lines below them.
        if line.ends_with(':') && !line.contains(' ') && !line.contains('<') {
            current_file = Some(line.trim_end_matches(':').to_string());
            continue;
        }
        let Some(sig) = parse_fn_line(line)
            .or_else(|| parse_const_line(line))
            .or_else(|| parse_type_line(line))
        else {
            continue;
        };
        if sig.path.starts_with("std.") || sig.path == "std" {
            table.insert(sig);
            continue;
        }
        // `blood map` spells a name in full only when it differs from the
        // enclosing namespace: inside `namespace std.path;` it prints bare
        // `join(…)` / `parent(…)` and `OsPath.join(…)`, and inside
        // `namespace std.arena;` it prints `Arena.alloc(…)`. The file path
        // alone cannot tell whether the namespace is the directory
        // (`std/path/posix.blood` -> `std.path`), the directory plus the
        // file stem (`std/path.blood` -> `std.path`, `std/arena.blood` ->
        // `std.arena`), or both, so register the sig under each candidate
        // namespace - never overwriting a fully-spelled signature. The
        // wrong candidate is an inert extra path (e.g. `std.path.posix.join`);
        // the right one is what makes `std.path.join` resolvable at all.
        if let Some(file) = &current_file {
            if file.starts_with("std/") {
                for alias in derived_alias_paths(file, &sig.path) {
                    let mut alias_sig = sig.clone();
                    alias_sig.path = alias.clone();
                    let (receiver_base, method_name) =
                        method_parts(&alias, &params_of_signature(&sig.signature));
                    alias_sig.receiver_base = receiver_base;
                    alias_sig.method_name = method_name;
                    table.insert_if_absent(alias_sig);
                }
            }
        }
    }
    table
}

/// Candidate fully-qualified paths for a short `blood map` name under the
/// given `std/…/*.blood` file: directory-qualified (`std.path.join` for
/// `std/path/posix.blood`) and directory-plus-stem-qualified
/// (`std.path.posix.join`).
fn derived_alias_paths(file: &str, short_path: &str) -> Vec<String> {
    let stem_path = file.strip_suffix(".blood").unwrap_or(file);
    let segments: Vec<&str> = stem_path.split('/').collect();
    if segments.len() < 2 {
        return Vec::new();
    }
    let dir_ns = segments[..segments.len() - 1].join(".");
    let stem_ns = segments.join(".");
    let mut out = vec![format!("{dir_ns}.{short_path}")];
    if stem_ns != dir_ns {
        out.push(format!("{stem_ns}.{short_path}"));
    }
    out
}

/// Parameter-list text of a stored signature line (`pub fn f(a: str) -> …`).
fn params_of_signature(signature: &str) -> String {
    let Some(open) = signature.find('(') else {
        return String::new();
    };
    match matching_end(signature, open, b'(', b')') {
        Some(close) => signature[open + 1..close].to_string(),
        None => String::new(),
    }
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Split on commas that are not nested inside `<>(){}[]`.
pub fn split_top_level(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'<' | b'(' | b'{' | b'[' => depth += 1,
            b'>' | b')' | b'}' | b']' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(s[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    parts
}

fn matching_end(s: &str, open: usize, open_ch: u8, close_ch: u8) -> Option<usize> {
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

fn parse_fn_line(line: &str) -> Option<StdSig> {
    let rest = line.strip_prefix("pub fn ")?;
    let paren = rest.find('(')?;
    let name_part = rest[..paren].trim();
    let (path, generics) = match name_part.find('<') {
        Some(lt) => {
            let path = name_part[..lt].trim().to_string();
            let end = matching_end(name_part, lt, b'<', b'>')?;
            let inner = &name_part[lt + 1..end];
            let generics = split_top_level(inner)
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
                .collect();
            (path, generics)
        }
        None => (name_part.to_string(), Vec::new()),
    };
    // Short names are accepted here; `parse_map_sig_output` qualifies
    // them from the enclosing file header. Fully-spelled `std.…` names
    // pass through unchanged.
    let close = matching_end(rest, paren, b'(', b')')?;
    let params = &rest[paren + 1..close];
    let after = rest[close + 1..].trim();
    let return_type = extract_return_type(after);

    let (receiver_base, method_name) = method_parts(&path, params);
    Some(StdSig {
        path,
        signature: collapse_ws(line),
        return_type,
        generics,
        receiver_base,
        method_name,
    })
}

/// Extract the return type from the text after a function parameter list,
/// stripping trailing Blood clauses (`needs`, `fails`, `requires`,
/// `ensures`, `from`, `where`, and intrinsic/extern `= ...`).
fn extract_return_type(after: &str) -> Option<String> {
    let Some(ret) = after.strip_prefix("->") else {
        return Some("()".to_string());
    };
    let mut end = ret.len();
    for marker in [
        " needs ",
        " fails ",
        " requires ",
        " ensures ",
        " from ",
        " where ",
        " =",
    ] {
        if let Some(pos) = find_top_level(ret, marker) {
            end = end.min(pos);
        }
    }
    let slice = ret[..end].trim();
    // `blood map` wraps long `ensures`/`requires` bodies to the next line,
    // leaving a bare trailing keyword on the signature line.
    let slice = slice
        .strip_suffix(" ensures")
        .or_else(|| slice.strip_suffix(" requires"))
        .unwrap_or(slice)
        .trim();
    Some(collapse_ws(slice))
}

/// Parse a `pub struct` / `pub linear struct` / `pub enum` / `pub trait` /
/// `pub ... service` / `pub layer` / `pub type` declaration line so types
/// with no `pub fn` children in `blood map` still appear in completions.
/// `return_type` is `None` so value inference ignores these entries.
fn parse_type_line(line: &str) -> Option<StdSig> {
    let rest = [
        "pub shareable extern service ",
        "pub shareable service ",
        "pub extern service ",
        "pub linear struct ",
        "pub struct ",
        "pub enum ",
        "pub trait ",
        "pub service ",
        "pub layer ",
        "pub type ",
    ]
    .iter()
    .find_map(|prefix| line.strip_prefix(prefix))?;
    let name_part = rest.split(['<', '{', '(', '=', ':', ' ']).next()?.trim();
    if name_part.is_empty() {
        return None;
    }
    Some(StdSig {
        path: name_part.to_string(),
        signature: collapse_ws(line),
        return_type: None,
        generics: Vec::new(),
        receiver_base: None,
        method_name: None,
    })
}

fn parse_const_line(line: &str) -> Option<StdSig> {
    let rest = line.strip_prefix("pub const ")?;
    let colon = find_top_level(rest, ":")?;
    let path = rest[..colon].trim().to_string();
    if path.is_empty() {
        return None;
    }
    let ty = collapse_ws(
        rest[colon + 1..]
            .trim()
            .split(" =")
            .next()
            .unwrap_or("")
            .trim(),
    );
    Some(StdSig {
        return_type: if ty.is_empty() { None } else { Some(ty) },
        signature: collapse_ws(line),
        path,
        generics: Vec::new(),
        receiver_base: None,
        method_name: None,
    })
}

/// Method-style entries look like `std.Vec.push_byte`, `std.bytes.Bytes.push_u64`,
/// or the numeric intrinsics `std.i64.to_i32`. The segment before the final
/// one is the type name, and the first parameter carries the receiver type;
/// the entry counts as a method only when those agree. That equality check
/// (not capitalization) is what keeps plain functions such as
/// `std.text.join(parts: Vec<str>, …)` out while admitting lowercase numeric
/// type segments like `i64`.
fn method_parts(path: &str, params: &str) -> (Option<String>, Option<String>) {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.len() < 3 {
        return (None, None);
    }
    let type_seg = segments[segments.len() - 2];
    let method = segments[segments.len() - 1];
    let Some(first) = split_top_level(params).into_iter().next() else {
        return (None, None);
    };
    let Some((_, ty)) = first.split_once(':') else {
        return (None, None);
    };
    let ty_trimmed = ty.trim();
    let ty_stripped = ty_trimmed
        .strip_prefix("move ")
        .or_else(|| ty_trimmed.strip_prefix("mut "))
        .or_else(|| ty_trimmed.strip_prefix("view "))
        .unwrap_or(ty_trimmed);
    let base = ty_stripped
        .split('<')
        .next()
        .unwrap_or("")
        .trim()
        .rsplit('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    // Blood exposes primitive `str` methods under `std.text.*` (e.g.
    // `std.text.strip_prefix(s: str, prefix: str)`). Plain functions in
    // `std.text` like `join(parts: Vec<str>, …)` have a different first
    // parameter base, so they are still excluded.
    let is_str_text_method =
        segments.len() == 3 && segments[0] == "std" && type_seg == "text" && base == "str";
    if base.is_empty() || (base != type_seg && !is_str_text_method) {
        (None, None)
    } else {
        (Some(base), Some(method.to_string()))
    }
}

fn find_top_level(s: &str, needle: &str) -> Option<usize> {
    let mut depth = 0i32;
    let bytes = s.as_bytes();
    let nb = needle.as_bytes();
    let mut i = 0usize;
    while i + nb.len() <= bytes.len() {
        match bytes[i] {
            b'<' | b'(' | b'{' | b'[' => depth += 1,
            b'>' | b')' | b'}' | b']' => depth -= 1,
            _ => {
                if depth == 0 && &bytes[i..i + nb.len()] == nb {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"std/sys/fs/stat.blood:
  pub fn std.sys.cwd() -> str needs { std.sys.FsSys } fails { std.sys.IoError }
  pub fn std.text.join(parts: Vec<str>, sep: str) -> str
  pub fn std.Vec.push_byte(mut v: Vec<u8>, x: u8)
  pub fn std.bytes.Bytes.push_u64(mut b: std.bytes.Bytes, x: u64)
  pub fn std.Map.union_with<K: std.Eq + std.Hash, V>(move a: Map<K, V>, move b: Map<K, V>) -> Map<K, V>
  pub fn std.json.encode<T: std.Json>(x: T) -> str fails { std.json.Bad }
  pub const std.draw.MAX_DEPTH: u64
  pub fn std.i64.to_i32(x: i64) -> i32 = @intrinsic("cast")
  pub fn std.i64.to_u64(x: i64) -> u64 = @intrinsic("cast")
  pub fn std.u64.bit(x: u64, i: u64) -> bool requires i < 64
  pub fn std.bytes.find(buf: [u8], from: u64, to: u64, needle: [u8]) -> u64 requires from <= to && to <= buf.len ensures
  pub fn std.bytes.trim_ascii(d: [u8]) -> [u8] from { d }
  pub fn std.text.strip_prefix(s: str, prefix: str) -> str fails { NotFound }
  pub fn std.text.len(s: str) -> u64 = @intrinsic("str_len")
  pub enum std.enc.Case
  pub struct Vec<T>
std/compress/zstd.blood:
  pub fn Decoder.pending(d: view Decoder, max_len: u64) -> [u8] from { d }
std/path/posix.blood:
  pub fn join(base: str, child: str) -> str
  pub fn parent(p: str) -> str fails { NotFound }
std/path.blood:
  pub fn normalize(p: str) -> str
std/arena.blood:
  pub fn Arena.alloc<Id: Ordinal, T>(mut a: Arena<Id, T>, move value: T) -> Id
"#;

    #[test]
    fn parses_map_sig_output() {
        let table = parse_map_sig_output(SAMPLE);
        let cwd = table.get("std.sys.cwd").unwrap();
        assert_eq!(cwd.return_type.as_deref(), Some("str"));

        let join = table.get("std.text.join").unwrap();
        assert_eq!(join.return_type.as_deref(), Some("str"));
        assert_eq!(join.receiver_base, None);

        let push = table.get("std.Vec.push_byte").unwrap();
        assert_eq!(push.return_type.as_deref(), Some("()"));
        assert_eq!(push.receiver_base.as_deref(), Some("Vec"));
        assert_eq!(push.method_name.as_deref(), Some("push_byte"));

        let bytes_push = table.get("std.bytes.Bytes.push_u64").unwrap();
        assert_eq!(bytes_push.receiver_base.as_deref(), Some("Bytes"));

        let union = table.get("std.Map.union_with").unwrap();
        assert_eq!(union.generics, vec!["K".to_string(), "V".to_string()]);
        assert_eq!(union.return_type.as_deref(), Some("Map<K, V>"));

        let encode = table.get("std.json.encode").unwrap();
        assert_eq!(encode.generics, vec!["T".to_string()]);
        assert_eq!(encode.return_type.as_deref(), Some("str"));

        let konst = table.get("std.draw.MAX_DEPTH").unwrap();
        assert_eq!(konst.return_type.as_deref(), Some("u64"));

        let to_i32 = table.get_method("i64", "to_i32").unwrap();
        assert_eq!(to_i32.return_type.as_deref(), Some("i32"));
        assert_eq!(
            table.get("std.i64.to_i32").unwrap().return_type.as_deref(),
            Some("i32")
        );
        // Plain functions are not indexed as methods of their first param.
        assert!(table.get_method("Vec", "join").is_none());
        assert!(table.get_method("text", "join").is_none());
        assert!(table.get_method("Vec", "push_byte").is_some());
        assert!(table.get_method("Bytes", "push_u64").is_some());
        assert!(table.get("Vec").is_none());

        // Names `blood map` spells bare inside their namespace are
        // qualified from the file header: `join` in
        // `std/path/posix.blood` is `std.path.join`, and `Arena.alloc`
        // in `std/arena.blood` is `std.arena.Arena.alloc`.
        let join = table.get("std.path.join").unwrap();
        assert_eq!(join.return_type.as_deref(), Some("str"));
        assert_eq!(join.receiver_base, None);
        assert_eq!(
            table.get("std.path.parent").unwrap().return_type.as_deref(),
            Some("str")
        );
        assert_eq!(
            table
                .get("std.path.normalize")
                .unwrap()
                .return_type
                .as_deref(),
            Some("str")
        );
        let alloc = table.get("std.arena.Arena.alloc").unwrap();
        assert_eq!(alloc.return_type.as_deref(), Some("Id"));
        assert_eq!(alloc.receiver_base.as_deref(), Some("Arena"));
        assert!(table.get_method("Arena", "alloc").is_some());

        // Trailing clauses are stripped from return types.
        assert_eq!(
            table.get("std.u64.bit").unwrap().return_type.as_deref(),
            Some("bool")
        );
        assert_eq!(
            table.get("std.bytes.find").unwrap().return_type.as_deref(),
            Some("u64")
        );
        assert_eq!(
            table
                .get("std.bytes.trim_ascii")
                .unwrap()
                .return_type
                .as_deref(),
            Some("[u8]")
        );

        // `view T` receiver methods are indexed on `T`.
        let pending = table.get_method("Decoder", "pending").unwrap();
        assert_eq!(pending.return_type.as_deref(), Some("[u8]"));

        // `std.text.*` functions taking `str` are indexed as `str` methods;
        // plain functions like `std.text.join(Vec<str>, str)` are not.
        assert_eq!(
            table
                .get_method("str", "strip_prefix")
                .unwrap()
                .return_type
                .as_deref(),
            Some("str")
        );
        assert_eq!(
            table
                .get_method("str", "len")
                .unwrap()
                .return_type
                .as_deref(),
            Some("u64")
        );
        assert!(table.get_method("str", "join").is_none());

        // Type declarations appear in `children_of` with `return_type: None`.
        let enc_case = table.get("std.enc.Case").unwrap();
        assert_eq!(enc_case.return_type, None);
    }

    // Verbatim-shaped `blood show std.sys.Fs std.sys.FsSys` output (numbered
    // source lines), trimmed.
    const SHOW: &str = r#"// std.sys.Fs  std/sys/fs.blood
  4 | pub shareable service std.sys.Fs default std.sys.SystemFs {
  5 |     fn read(path: str) -> std.Vec<u8> fails { std.sys.IoError };
  9 |     fn read_text(path: str) -> str fails { std.sys.IoError, std.Malformed };
 16 |     fn list_lossless(dir: str) -> std.os.DirListing fails { std.sys.IoError } { std.os.DirListing { entries: std.sys.Fs.list(dir)? } }
 37 |     fn exists(path: str) -> bool fails { std.sys.IoError };
 38 |     fn make_dir_all(path: str) fails { std.sys.IoError };
 40 | }
// std.sys.FsSys  std/sys/fs/stat.blood
  6 | pub shareable extern service std.sys.FsSys {
 13 |     fn getcwd(mut buf: [u8]) -> u64 = "getcwd";
 14 |     fn getpid() -> i32 = "getpid";
 30 | }
"#;

    #[test]
    fn parses_service_show_output() {
        let mut table = StdSigTable::default();
        parse_service_show_output(SHOW, &mut table);

        let exists = table.get("std.sys.Fs.exists").unwrap();
        assert_eq!(exists.return_type.as_deref(), Some("bool"));

        let read_text = table.get("std.sys.Fs.read_text").unwrap();
        assert_eq!(read_text.return_type.as_deref(), Some("str"));

        let list_lossless = table.get("std.sys.Fs.list_lossless").unwrap();
        assert_eq!(
            list_lossless.return_type.as_deref(),
            Some("std.os.DirListing")
        );
        assert!(
            !list_lossless.signature.contains("DirListing {"),
            "{}",
            list_lossless.signature
        );

        let mkdir = table.get("std.sys.Fs.make_dir_all").unwrap();
        assert_eq!(mkdir.return_type.as_deref(), Some("()"));

        let getcwd = table.get("std.sys.FsSys.getcwd").unwrap();
        assert_eq!(getcwd.return_type.as_deref(), Some("u64"));

        let services = service_paths_from_map(
            "  pub shareable service std.sys.Fs default std.sys.SystemFs\n  pub service std.mem.Arena\n",
        );
        assert_eq!(
            services,
            vec!["std.sys.Fs".to_string(), "std.mem.Arena".to_string()]
        );
    }
}
