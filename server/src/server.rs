use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::RwLock;
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer};
use tracing::{debug, info};

use crate::features::inlay_hints::InlayHintSettings;
use crate::features::{
    code_action, code_lens, completion, hover, inlay_hints, navigation, rename, semantic_tokens,
    signature_help,
};
use crate::upstream::UpstreamClient;
use crate::workspace::Workspace;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub blood_bin: String,
    pub enable_upstream: bool,
    pub log_level: String,
    pub code_lens_enabled: bool,
    pub inlay_hints: InlayHintSettings,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            blood_bin: "blood".to_string(),
            enable_upstream: true,
            log_level: "warn".to_string(),
            code_lens_enabled: true,
            inlay_hints: InlayHintSettings::default(),
        }
    }
}

pub struct BloodLanguageServer {
    client: Client,
    config: RwLock<ServerConfig>,
    workspace: Arc<Workspace>,
    upstream: RwLock<Option<Arc<UpstreamClient>>>,
}

impl BloodLanguageServer {
    pub fn new(client: Client, config: ServerConfig) -> Self {
        let workspace = Workspace::new();
        workspace.set_blood_bin(config.blood_bin.clone());
        Self {
            client,
            config: RwLock::new(config),
            workspace: Arc::new(workspace),
            upstream: RwLock::new(None),
        }
    }

    async fn upstream(&self) -> Option<Arc<UpstreamClient>> {
        self.upstream.read().await.clone()
    }

    async fn apply_settings_value(&self, settings: &Value) {
        let root = settings.get("blood").unwrap_or(settings);
        let mut cfg = self.config.write().await;

        if let Some(bin) = root.pointer("/executablePath").and_then(Value::as_str) {
            if !bin.trim().is_empty() {
                cfg.blood_bin = bin.to_string();
                self.workspace.set_blood_bin(bin);
            }
        }
        if let Some(enabled) = root.pointer("/codeLens/enable").and_then(Value::as_bool) {
            cfg.code_lens_enabled = enabled;
        }
        if let Some(th) = root
            .pointer("/inlayHints/typeHints")
            .and_then(Value::as_bool)
        {
            cfg.inlay_hints.type_hints = th;
        }
        if let Some(ph) = root
            .pointer("/inlayHints/parameterHints")
            .and_then(Value::as_bool)
        {
            cfg.inlay_hints.parameter_hints = ph;
        }
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for BloodLanguageServer {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        if let Some(init_opts) = &params.initialization_options {
            self.apply_settings_value(init_opts).await;
        }

        let root_uri = params.root_uri.clone().or_else(|| {
            params
                .workspace_folders
                .as_ref()
                .and_then(|wf| wf.first().map(|f| f.uri.clone()))
        });
        let root_path = root_uri.as_ref().and_then(|u| u.to_file_path().ok());

        if let Some(ref path) = root_path {
            self.workspace.index_root(path);
        }

        // Load compiler std signatures in the background for local inference
        // (hover/inlay for locals and qualified std calls).
        {
            let ws = self.workspace.clone();
            std::thread::spawn(move || ws.load_std_sigs());
        }

        let cfg = self.config.read().await.clone();
        if cfg.enable_upstream {
            let upstream = UpstreamClient::start(
                &cfg.blood_bin,
                root_path.as_deref(),
                root_uri.as_ref().map(ToString::to_string),
                self.client.clone(),
            )
            .await;
            if let Some(up) = upstream {
                let mut guard = self.upstream.write().await;
                *guard = Some(Arc::new(up));
            }
        }

        let upstream_ver = self
            .upstream()
            .await
            .and_then(|u| u.server_version().map(ToString::to_string));

        let server_version = match upstream_ver {
            Some(v) => format!("{} (blood {})", env!("CARGO_PKG_VERSION"), v),
            None => format!("{} (standalone)", env!("CARGO_PKG_VERSION")),
        };

        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                position_encoding: Some(PositionEncodingKind::UTF16),
                text_document_sync: Some(TextDocumentSyncCapability::Options(
                    TextDocumentSyncOptions {
                        open_close: Some(true),
                        change: Some(TextDocumentSyncKind::FULL),
                        save: Some(TextDocumentSyncSaveOptions::SaveOptions(SaveOptions {
                            include_text: Some(false),
                        })),
                        ..Default::default()
                    },
                )),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                definition_provider: Some(OneOf::Left(true)),
                references_provider: Some(OneOf::Left(true)),
                document_highlight_provider: Some(OneOf::Left(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                workspace_symbol_provider: Some(OneOf::Left(true)),
                folding_range_provider: Some(FoldingRangeProviderCapability::Simple(true)),
                completion_provider: Some(CompletionOptions {
                    resolve_provider: Some(false),
                    trigger_characters: Some(vec![".".to_string(), "@".to_string()]),
                    ..Default::default()
                }),
                signature_help_provider: Some(SignatureHelpOptions {
                    trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
                    retrigger_characters: Some(vec![",".to_string()]),
                    ..Default::default()
                }),
                code_action_provider: Some(CodeActionProviderCapability::Options(
                    CodeActionOptions {
                        code_action_kinds: Some(vec![
                            CodeActionKind::QUICKFIX,
                            CodeActionKind::REFACTOR,
                            CodeActionKind::REFACTOR_REWRITE,
                        ]),
                        ..Default::default()
                    },
                )),
                rename_provider: Some(OneOf::Right(RenameOptions {
                    prepare_provider: Some(true),
                    work_done_progress_options: WorkDoneProgressOptions::default(),
                })),
                inlay_hint_provider: Some(OneOf::Left(true)),
                semantic_tokens_provider: Some(
                    SemanticTokensServerCapabilities::SemanticTokensOptions(
                        SemanticTokensOptions {
                            legend: semantic_tokens::legend(),
                            range: Some(false),
                            full: Some(SemanticTokensFullOptions::Bool(true)),
                            ..Default::default()
                        },
                    ),
                ),
                code_lens_provider: Some(CodeLensOptions {
                    resolve_provider: Some(false),
                }),
                ..Default::default()
            },
            server_info: Some(ServerInfo {
                name: "blood-lsp".to_string(),
                version: Some(server_version),
            }),
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        let mode = match self.upstream().await {
            Some(u) => format!(
                "hybrid mode (upstream blood {})",
                u.server_version().unwrap_or("unknown")
            ),
            None => "standalone mode".to_string(),
        };
        info!(%mode, "blood-lsp initialized");
        self.client
            .log_message(MessageType::INFO, format!("blood-lsp ready in {mode}"))
            .await;
    }

    async fn shutdown(&self) -> Result<()> {
        if let Some(up) = self.upstream().await {
            up.shutdown().await;
        }
        Ok(())
    }

    async fn did_change_configuration(&self, params: DidChangeConfigurationParams) {
        self.apply_settings_value(&params.settings).await;
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let td = params.text_document;
        self.workspace
            .open_doc(td.uri.clone(), td.text.clone(), td.version);

        if let Some(up) = self.upstream().await {
            up.notify(
                "textDocument/didOpen",
                json!({
                    "textDocument": {
                        "uri": td.uri,
                        "languageId": td.language_id,
                        "version": td.version,
                        "text": td.text,
                    }
                }),
            )
            .await;
        }
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        if let Some(change) = params.content_changes.into_iter().last() {
            let uri = params.text_document.uri;
            let version = params.text_document.version;
            self.workspace
                .update_doc(&uri, change.text.clone(), version);

            if let Some(up) = self.upstream().await {
                up.notify(
                    "textDocument/didChange",
                    json!({
                        "textDocument": { "uri": uri, "version": version },
                        "contentChanges": [{ "text": change.text }],
                    }),
                )
                .await;
            }
        }
    }

    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        if let Some(up) = self.upstream().await {
            up.notify(
                "textDocument/didSave",
                json!({ "textDocument": { "uri": params.text_document.uri } }),
            )
            .await;
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;
        self.workspace.close_doc(&uri);

        if let Some(up) = self.upstream().await {
            up.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            )
            .await;
        }
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;

        // 0. Blood keyword & attribute documentation takes priority over enclosing-item hovers
        if let Some(doc) = self.workspace.get(uri) {
            if let Some(h) = hover::provide_keyword_or_attr_hover(&doc, pos) {
                return Ok(Some(h));
            }
        }

        // 1. Fresh overlay symbols first: upstream's definition index is a
        // startup snapshot and answers stale neighbours for symbols defined
        // or changed since startup. Locals/params/workspace decls from the
        // current buffer beat a stale upstream answer; stdlib and other
        // compiler-exact hovers still fall through to upstream below.
        if let Some(doc) = self.workspace.get(uri) {
            if let Some(h) = hover::provide_fresh_hover(&self.workspace, &doc, pos) {
                return Ok(Some(h));
            }
        }

        // 2. Try compiler-exact hover from upstream `blood lsp`
        if let Some(up) = self.upstream().await {
            if let Some(resp) = up
                .request(
                    "textDocument/hover",
                    serde_json::to_value(&params).unwrap_or(Value::Null),
                    Duration::from_secs(3),
                )
                .await
            {
                if let Some(result) = resp.get("result") {
                    if !result.is_null() {
                        if let Ok(h) = serde_json::from_value::<Hover>(result.clone()) {
                            return Ok(Some(h));
                        }
                    }
                }
            }
        }

        // 2. Fallback to rich local/stdlib/keyword hover
        let Some(doc) = self.workspace.get(uri) else {
            return Ok(None);
        };
        Ok(hover::provide_local_hover(&self.workspace, &doc, pos))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;

        // Local first for the same freshness reason as hover: upstream may
        // answer an empty result for a symbol defined after its snapshot,
        // which would shadow the correct local declaration in the overlay.
        if let Some(doc) = self.workspace.get(uri) {
            if let Some(loc) = navigation::provide_local_definition(&self.workspace, &doc, pos) {
                return Ok(Some(GotoDefinitionResponse::Scalar(loc)));
            }
        }

        if let Some(up) = self.upstream().await {
            if let Some(resp) = up
                .request(
                    "textDocument/definition",
                    serde_json::to_value(&params).unwrap_or(Value::Null),
                    Duration::from_secs(3),
                )
                .await
            {
                if let Some(result) = resp.get("result") {
                    if !result.is_null() {
                        if let Ok(def) =
                            serde_json::from_value::<GotoDefinitionResponse>(result.clone())
                        {
                            return Ok(Some(def));
                        }
                    }
                }
            }
        }

        let Some(doc) = self.workspace.get(uri) else {
            return Ok(None);
        };
        Ok(
            navigation::provide_local_definition(&self.workspace, &doc, pos)
                .map(GotoDefinitionResponse::Scalar),
        )
    }

    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(doc) = self.workspace.get(uri) else {
            return Ok(None);
        };
        let locs = navigation::provide_references(
            &self.workspace,
            &doc,
            pos,
            params.context.include_declaration,
        );
        Ok(Some(locs))
    }

    async fn document_highlight(
        &self,
        params: DocumentHighlightParams,
    ) -> Result<Option<Vec<DocumentHighlight>>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(doc) = self.workspace.get(uri) else {
            return Ok(None);
        };
        Ok(Some(navigation::provide_document_highlights(&doc, pos)))
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        // Fresh overlay symbols beat upstream's startup snapshot (which
        // misses functions defined after startup).
        if let Some(doc) = self.workspace.get(&params.text_document.uri) {
            let syms = navigation::provide_local_document_symbols(&doc);
            if !syms.is_empty() {
                return Ok(Some(DocumentSymbolResponse::Nested(syms)));
            }
        }

        if let Some(up) = self.upstream().await {
            if let Some(resp) = up
                .request(
                    "textDocument/documentSymbol",
                    serde_json::to_value(&params).unwrap_or(Value::Null),
                    Duration::from_secs(3),
                )
                .await
            {
                if let Some(result) = resp.get("result") {
                    if let Ok(syms) = serde_json::from_value::<Vec<DocumentSymbol>>(result.clone())
                    {
                        if !syms.is_empty() {
                            return Ok(Some(DocumentSymbolResponse::Nested(syms)));
                        }
                    }
                }
            }
        }

        let Some(doc) = self.workspace.get(&params.text_document.uri) else {
            return Ok(None);
        };
        Ok(Some(DocumentSymbolResponse::Nested(
            navigation::provide_local_document_symbols(&doc),
        )))
    }

    async fn symbol(
        &self,
        params: WorkspaceSymbolParams,
    ) -> Result<Option<Vec<SymbolInformation>>> {
        if let Some(up) = self.upstream().await {
            if let Some(resp) = up
                .request(
                    "workspace/symbol",
                    serde_json::to_value(&params).unwrap_or(Value::Null),
                    Duration::from_secs(3),
                )
                .await
            {
                if let Some(result) = resp.get("result") {
                    if let Ok(syms) =
                        serde_json::from_value::<Vec<SymbolInformation>>(result.clone())
                    {
                        if !syms.is_empty() {
                            return Ok(Some(syms));
                        }
                    }
                }
            }
        }

        Ok(Some(navigation::provide_local_workspace_symbols(
            &self.workspace,
            &params.query,
        )))
    }

    async fn folding_range(&self, params: FoldingRangeParams) -> Result<Option<Vec<FoldingRange>>> {
        if let Some(up) = self.upstream().await {
            if let Some(resp) = up
                .request(
                    "textDocument/foldingRange",
                    serde_json::to_value(&params).unwrap_or(Value::Null),
                    Duration::from_secs(3),
                )
                .await
            {
                if let Some(result) = resp.get("result") {
                    if let Ok(ranges) = serde_json::from_value::<Vec<FoldingRange>>(result.clone())
                    {
                        if !ranges.is_empty() {
                            return Ok(Some(ranges));
                        }
                    }
                }
            }
        }

        let Some(doc) = self.workspace.get(&params.text_document.uri) else {
            return Ok(None);
        };
        Ok(Some(navigation::provide_local_folding_ranges(&doc)))
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(doc) = self.workspace.get(uri) else {
            return Ok(None);
        };
        let items = completion::provide_completions(&self.workspace, &doc, pos);
        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn signature_help(&self, params: SignatureHelpParams) -> Result<Option<SignatureHelp>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(doc) = self.workspace.get(uri) else {
            return Ok(None);
        };
        Ok(signature_help::provide_signature_help(
            &self.workspace,
            &doc,
            pos,
        ))
    }

    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        let Some(doc) = self.workspace.get(&params.text_document.uri) else {
            return Ok(None);
        };
        let actions = code_action::provide_code_actions(&doc, &params);
        debug!(count = actions.len(), "computed code actions");
        Ok(Some(actions))
    }

    async fn prepare_rename(
        &self,
        params: TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>> {
        let Some(doc) = self.workspace.get(&params.text_document.uri) else {
            return Ok(None);
        };
        Ok(rename::prepare_rename(&doc, params.position))
    }

    async fn rename(&self, params: RenameParams) -> Result<Option<WorkspaceEdit>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(doc) = self.workspace.get(uri) else {
            return Ok(None);
        };
        Ok(rename::provide_rename(
            &self.workspace,
            &doc,
            pos,
            &params.new_name,
        ))
    }

    async fn inlay_hint(&self, params: InlayHintParams) -> Result<Option<Vec<InlayHint>>> {
        let Some(doc) = self.workspace.get(&params.text_document.uri) else {
            return Ok(None);
        };
        let settings = self.config.read().await.inlay_hints.clone();
        Ok(Some(inlay_hints::provide_inlay_hints(
            &self.workspace,
            &doc,
            params.range,
            &settings,
        )))
    }

    async fn semantic_tokens_full(
        &self,
        params: SemanticTokensParams,
    ) -> Result<Option<SemanticTokensResult>> {
        let Some(doc) = self.workspace.get(&params.text_document.uri) else {
            return Ok(None);
        };
        let tokens = semantic_tokens::provide_semantic_tokens(&self.workspace, &doc);
        Ok(Some(SemanticTokensResult::Tokens(tokens)))
    }

    async fn code_lens(&self, params: CodeLensParams) -> Result<Option<Vec<CodeLens>>> {
        if !self.config.read().await.code_lens_enabled {
            return Ok(Some(Vec::new()));
        }
        let Some(doc) = self.workspace.get(&params.text_document.uri) else {
            return Ok(None);
        };
        Ok(Some(code_lens::provide_code_lenses(&doc)))
    }
}
