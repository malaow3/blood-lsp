use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{json, Value};
use tempfile::tempdir;
use url::Url;

struct LspHarness {
    child: Child,
    reader: BufReader<std::process::ChildStdout>,
    next_id: i64,
}

impl LspHarness {
    fn spawn(args: &[&str], cwd: &Path) -> Self {
        let bin = env!("CARGO_BIN_EXE_blood-lsp");
        let mut child = Command::new(bin)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn blood-lsp");
        let stdout = child.stdout.take().expect("stdout");
        Self {
            child,
            reader: BufReader::new(stdout),
            next_id: 1,
        }
    }

    fn send(&mut self, msg: &Value) {
        let body = serde_json::to_vec(msg).unwrap();
        let stdin = self.child.stdin.as_mut().unwrap();
        write!(stdin, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        stdin.write_all(&body).unwrap();
        stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }));
        loop {
            let msg = self.recv();
            if msg.get("id").and_then(Value::as_i64) == Some(id) {
                return msg;
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }));
    }

    fn recv(&mut self) -> Value {
        let mut content_len = 0usize;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self.reader.read_line(&mut line).expect("read header");
            assert!(n > 0, "unexpected EOF from blood-lsp");
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                if k.trim().eq_ignore_ascii_case("Content-Length") {
                    content_len = v.trim().parse().unwrap();
                }
            }
        }
        let mut buf = vec![0u8; content_len];
        self.reader.read_exact(&mut buf).expect("read body");
        serde_json::from_slice(&buf).expect("parse json")
    }

    fn shutdown(mut self) {
        let _ = self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        let _ = self.child.wait();
    }
}

#[test]
fn standalone_lsp_full_feature_suite() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("demo.blood");
    let src = r#"namespace demo

/// A 2D vector.
@derive(Copy, Eq)
pub struct Vec2 {
    pub x: i64,
    pub y: i64,
}

/// Add two vectors.
pub fn add(a: Vec2, b: Vec2) -> Vec2 {
    Vec2 { x: a.x + b.x, y: a.y + b.y }
}

pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    let origin = Vec2 { x: 0, y: 0 }
    let delta = Vec2 { x: 3, y: 4 }
    let sum = add(origin, delta)
    std.sys.Stdio.write_out("ok\n")?
}

test "adds vectors" {
    let mut bad = 1
    let len = "abc".len
    assert add(Vec2 { x: 1, y: 2 }, Vec2 { x: 3, y: 4 }).x == 4
}
"#;
    std::fs::write(&file_path, src).unwrap();
    let root_uri = Url::from_file_path(dir.path()).unwrap().to_string();
    let file_uri = Url::from_file_path(&file_path).unwrap().to_string();

    let mut lsp = LspHarness::spawn(&["--no-upstream"], dir.path());

    // 1. Initialize & check advertised capabilities
    let init = lsp.request(
        "initialize",
        json!({
            "processId": null,
            "rootUri": root_uri,
            "capabilities": {}
        }),
    );
    let caps = &init["result"]["capabilities"];
    assert_eq!(caps["hoverProvider"], json!(true));
    assert_eq!(caps["definitionProvider"], json!(true));
    assert_eq!(caps["referencesProvider"], json!(true));
    assert_eq!(caps["documentHighlightProvider"], json!(true));
    assert_eq!(caps["inlayHintProvider"], json!(true));
    assert!(caps["completionProvider"].is_object());
    assert!(caps["signatureHelpProvider"].is_object());
    assert!(caps["semanticTokensProvider"].is_object());
    assert!(caps["codeLensProvider"].is_object());
    assert!(caps["renameProvider"].is_object());
    assert!(caps["codeActionProvider"].is_object());

    lsp.notify("initialized", json!({}));
    lsp.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": file_uri,
                "languageId": "blood",
                "version": 1,
                "text": src
            }
        }),
    );

    // 2. Document symbols
    let syms = lsp.request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": file_uri } }),
    );
    let sym_names: Vec<&str> = syms["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(sym_names.contains(&"Vec2"));
    assert!(sym_names.contains(&"add"));
    assert!(sym_names.contains(&"main"));
    assert!(sym_names.contains(&"adds vectors"));

    // 3. Hover on `add` call site (line 17: `    let sum = add(origin, delta)`)
    let hover = lsp.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 17, "character": 15 }
        }),
    );
    let hover_md = hover["result"]["contents"]["value"].as_str().unwrap();
    assert!(hover_md.contains("pub fn add(a: Vec2, b: Vec2) -> Vec2"));
    assert!(hover_md.contains("Add two vectors."));

    // 4. Go to definition on `add` call site
    let def = lsp.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 17, "character": 15 }
        }),
    );
    assert_eq!(def["result"]["range"]["start"]["line"], json!(10));

    // 5. Find references for `add`
    let refs = lsp.request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 10, "character": 8 },
            "context": { "includeDeclaration": true }
        }),
    );
    assert!(refs["result"].as_array().unwrap().len() >= 3);

    // 6. Signature help inside `add(origin, `
    let sig = lsp.request(
        "textDocument/signatureHelp",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 17, "character": 26 }
        }),
    );
    assert_eq!(sig["result"]["activeParameter"], json!(1));
    assert!(sig["result"]["signatures"][0]["label"]
        .as_str()
        .unwrap()
        .contains("add"));

    // 7. Code actions: `let mut bad = 1` (line 22) and `.len` (line 23)
    let actions = lsp.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": file_uri },
            "range": {
                "start": { "line": 22, "character": 0 },
                "end": { "line": 23, "character": 25 }
            },
            "context": { "diagnostics": [] }
        }),
    );
    let titles: Vec<&str> = actions["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["title"].as_str().unwrap())
        .collect();
    assert!(titles.iter().any(|t| t.contains("redundant `mut`")));
    assert!(titles.iter().any(|t| t.contains(".len()")));

    // 8. Inlay hints (`let origin: Vec2`, `let sum: Vec2`, parameter hints)
    let hints = lsp.request(
        "textDocument/inlayHint",
        json!({
            "textDocument": { "uri": file_uri },
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 26, "character": 0 }
            }
        }),
    );
    let hint_labels: Vec<&str> = hints["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["label"].as_str().unwrap())
        .collect();
    assert!(hint_labels.contains(&": Vec2"));
    assert!(hint_labels.contains(&"a: "));
    assert!(hint_labels.contains(&"b: "));

    // 9. CodeLenses for `main` and `test "adds vectors"`
    let lenses = lsp.request(
        "textDocument/codeLens",
        json!({ "textDocument": { "uri": file_uri } }),
    );
    let lens_titles: Vec<&str> = lenses["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["command"]["title"].as_str().unwrap())
        .collect();
    assert!(lens_titles
        .iter()
        .any(|t| t.contains("Run Test \"adds vectors\"")));
    assert!(lens_titles.iter().any(|t| t == &"▶ Run"));

    // 10. Semantic tokens
    let sem = lsp.request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": file_uri } }),
    );
    assert!(!sem["result"]["data"].as_array().unwrap().is_empty());

    // 11. Prepare rename & rename `Vec2` -> `Point2D`
    let prep = lsp.request(
        "textDocument/prepareRename",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 4, "character": 12 }
        }),
    );
    assert_eq!(prep["result"]["placeholder"], json!("Vec2"));

    let ren = lsp.request(
        "textDocument/rename",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 4, "character": 12 },
            "newName": "Point2D"
        }),
    );
    assert!(
        ren["result"]["changes"][&file_uri]
            .as_array()
            .unwrap()
            .len()
            >= 6
    );

    lsp.shutdown();
}

#[test]
fn hybrid_mode_with_real_blood_compiler_when_available() {
    let has_blood = Command::new("blood")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_blood {
        return;
    }

    let hello_dir = Path::new("/Users/chetanconikee/hello");
    if !hello_dir.join("main.blood").exists() {
        return;
    }

    let src = std::fs::read_to_string(hello_dir.join("main.blood")).unwrap();
    let root_uri = Url::from_file_path(hello_dir).unwrap().to_string();
    let file_uri = Url::from_file_path(hello_dir.join("main.blood"))
        .unwrap()
        .to_string();

    let mut lsp = LspHarness::spawn(&[], hello_dir);
    let init = lsp.request(
        "initialize",
        json!({
            "processId": null,
            "rootUri": root_uri,
            "capabilities": {}
        }),
    );
    let ver = init["result"]["serverInfo"]["version"].as_str().unwrap();
    assert!(
        ver.contains("blood "),
        "expected hybrid upstream version, got: {ver}"
    );

    lsp.notify("initialized", json!({}));
    lsp.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": file_uri,
                "languageId": "blood",
                "version": 1,
                "text": src
            }
        }),
    );

    // Compiler-backed hover on `greet`
    let hover = lsp.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 2, "character": 8 }
        }),
    );
    assert!(hover["result"]["contents"]["value"]
        .as_str()
        .unwrap()
        .contains("pub fn greet() -> str"));

    // Hybrid fallback hover on Blood keyword `needs` (line 6)
    let kw_hover = lsp.request(
        "textDocument/hover",
        json!({
            "textDocument": { "uri": file_uri },
            "position": { "line": 6, "character": 15 }
        }),
    );
    assert!(kw_hover["result"]["contents"]["value"]
        .as_str()
        .unwrap()
        .contains("effect services"));

    lsp.shutdown();
}

/// Local inference must resolve qualified std calls (via signatures loaded
/// from `blood map --sig 'std.*'` in the background at startup), `for`
/// loop variables, and field access - in standalone mode, where upstream
/// `blood lsp` cannot answer for locals at all.
#[test]
fn hover_and_inlay_infer_stdlib_and_loop_types() {
    let blood_bin = std::env::var_os("HOME")
        .map(|h| Path::new(&h).join(".blood/bin/blood"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| Path::new("blood").to_path_buf());
    let has_blood = Command::new(&blood_bin)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_blood {
        return;
    }

    let dir = tempdir().unwrap();
    let file_path = dir.path().join("demo.blood");
    let src = r#"namespace demo

pub struct Service {
    pub name: str,
    pub port: u64,
}

pub fn services() -> Vec<Service> {
    Vec.new<Service>()
}

pub fn main() needs { std.sys.Stdio, std.sys.FsSys } fails { std.sys.IoError } {
    let cwd = std.sys.cwd()?
    let joined = std.path.join(cwd, "sub")
    let data = try {
        std.sys.Fs.read_text(joined)?
    } catch {
        std.sys.IoError { .. } => joined
    }
    for s in services() {
        let nm = s.name
    }
}
"#;
    std::fs::write(&file_path, src).unwrap();
    let root_uri = Url::from_file_path(dir.path()).unwrap().to_string();
    let file_uri = Url::from_file_path(&file_path).unwrap().to_string();

    let mut lsp = LspHarness::spawn(
        &["--no-upstream", "--blood-bin", blood_bin.to_str().unwrap()],
        dir.path(),
    );
    let _ = lsp.request(
        "initialize",
        json!({
            "processId": null,
            "rootUri": root_uri,
            "capabilities": {}
        }),
    );
    lsp.notify("initialized", json!({}));
    lsp.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": file_uri,
                "languageId": "blood",
                "version": 1,
                "text": src
            }
        }),
    );

    // Signature loading runs on a background thread; poll hover on the
    // `cwd` binding until it resolves (line 12 is `let cwd = …`).
    let mut cwd_hover = String::new();
    for _ in 0..50 {
        let hover = lsp.request(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": file_uri },
                "position": { "line": 12, "character": 9 }
            }),
        );
        cwd_hover = hover["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if cwd_hover.contains("let cwd: str") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(
        cwd_hover.contains("let cwd: str"),
        "expected inferred `let cwd: str`, got: {cwd_hover}"
    );

    // Regression: `std.path.join` is spelled bare `join` in
    // `blood map --sig` output (its file declares `namespace std.path;`),
    // and a multi-line `try { … } catch { … }`
    // RHS must not truncate at the first line. Both resolved locals have
    // to hover as `str`, not `unknown`.
    for (line, expected) in [(13u32, "let joined: str"), (14u32, "let data: str")] {
        let hover = lsp.request(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": file_uri },
                "position": { "line": line, "character": 9 }
            }),
        );
        let value = hover["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .to_string();
        assert!(
            value.contains(expected),
            "expected inferred `{expected}` at line {line}, got: {value}"
        );
    }

    let hints = lsp.request(
        "textDocument/inlayHint",
        json!({
            "textDocument": { "uri": file_uri },
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 20, "character": 0 }
            }
        }),
    );
    let labels: Vec<String> = hints["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| match &h["label"] {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts.iter().filter_map(|p| p["value"].as_str()).collect(),
            other => other.to_string(),
        })
        .collect();
    assert!(labels.iter().any(|l| l == ": str"), "hints: {labels:?}");
    assert!(
        labels.iter().any(|l| l == ": Service"),
        "for-loop variable should infer Service, hints: {labels:?}"
    );

    lsp.shutdown();
}
