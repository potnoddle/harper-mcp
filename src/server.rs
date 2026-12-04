use std::path::PathBuf;

use rmcp::{
    ErrorData,
    handler::server::wrapper::{Json, Parameters},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::engine::{AddWordsReport, ApplyFixesReport, CheckWordsReport, HarperEngine, LintReport};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LintTextParams {
    /// Raw prose or Markdown text to check.
    pub text: String,
    /// English dialect: American (us), British (uk), Australian (au), Canadian (ca), or Indian (in). Defaults to American.
    #[serde(default)]
    pub dialect: Option<String>,
    /// Parse input as Markdown (ignores fenced code blocks and inline code). Defaults to true.
    #[serde(default)]
    pub markdown: Option<bool>,
    /// Optional explicit path to a .harper-dictionary.txt file. When omitted, auto-discovers upward from CWD.
    #[serde(default)]
    pub dict_path: Option<String>,
    /// Ad-hoc custom words to accept for this check without modifying any dictionary file.
    #[serde(default)]
    pub extra_words: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LintFileParams {
    /// Path to a local Markdown, prose, or documentation file to lint.
    pub path: String,
    /// English dialect: American (us), British (uk), Australian (au), Canadian (ca), or Indian (in). Defaults to American.
    #[serde(default)]
    pub dialect: Option<String>,
    /// Override Markdown parsing. When omitted, inferred from file extension (.md, .markdown, .mdx).
    #[serde(default)]
    pub markdown: Option<bool>,
    /// Optional explicit path to a .harper-dictionary.txt file. When omitted, walks upward from the file's parent directory.
    #[serde(default)]
    pub dict_path: Option<String>,
    /// Ad-hoc custom words to accept for this check.
    #[serde(default)]
    pub extra_words: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApplySafeFixesParams {
    /// Raw prose or Markdown text to fix automatically.
    pub text: String,
    /// English dialect: American (us), British (uk), Australian (au), Canadian (ca), or Indian (in). Defaults to American.
    #[serde(default)]
    pub dialect: Option<String>,
    /// Parse input as Markdown. Defaults to true.
    #[serde(default)]
    pub markdown: Option<bool>,
    /// Optional explicit path to a .harper-dictionary.txt file.
    #[serde(default)]
    pub dict_path: Option<String>,
    /// Ad-hoc custom words to ignore while fixing.
    #[serde(default)]
    pub extra_words: Vec<String>,
    /// When true, apply the top suggestion even when multiple suggestions exist. Defaults to false (single-suggestion lints only).
    #[serde(default)]
    pub auto_apply_first: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CheckWordsParams {
    /// List of words to verify against Harper's curated dictionary and workspace dictionary.
    pub words: Vec<String>,
    /// Optional explicit path to a .harper-dictionary.txt file.
    #[serde(default)]
    pub dict_path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddDictionaryWordsParams {
    /// Words to append to the workspace .harper-dictionary.txt file.
    pub words: Vec<String>,
    /// Optional path to target dictionary file. Defaults to discovered .harper-dictionary.txt or ./.harper-dictionary.txt.
    #[serde(default)]
    pub dict_path: Option<String>,
}

#[derive(Clone, Default)]
pub struct HarperMcpServer {
    engine: HarperEngine,
}

impl HarperMcpServer {
    pub fn new() -> Self {
        Self {
            engine: HarperEngine::new(),
        }
    }
}

fn internal_err(err: anyhow::Error) -> ErrorData {
    ErrorData::internal_error(err.to_string(), None)
}

#[tool_router]
impl HarperMcpServer {
    /// Lint prose or Markdown text locally using Harper's curated grammar and spell checker.
    #[tool(
        name = "lint_text",
        description = "Check prose or Markdown text for grammar, spelling, and style issues locally via embedded harper-core.",
        annotations(read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub fn lint_text(
        &self,
        Parameters(params): Parameters<LintTextParams>,
    ) -> Result<Json<LintReport>, ErrorData> {
        let dict_pb = params.dict_path.as_deref().map(PathBuf::from);
        let report = self
            .engine
            .lint_text(
                &params.text,
                params.dialect.as_deref(),
                params.markdown.unwrap_or(true),
                dict_pb.as_deref(),
                &params.extra_words,
            )
            .map_err(internal_err)?;
        Ok(Json(report))
    }

    /// Lint a local Markdown or text file locally with upward workspace dictionary auto-discovery.
    #[tool(
        name = "lint_file",
        description = "Read and lint a local file for grammar and spelling issues using embedded harper-core and workspace .harper-dictionary.txt discovery.",
        annotations(read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub fn lint_file(
        &self,
        Parameters(params): Parameters<LintFileParams>,
    ) -> Result<Json<LintReport>, ErrorData> {
        let file_pb = PathBuf::from(&params.path);
        let dict_pb = params.dict_path.as_deref().map(PathBuf::from);
        let report = self
            .engine
            .lint_file(
                &file_pb,
                params.dialect.as_deref(),
                params.markdown,
                dict_pb.as_deref(),
                &params.extra_words,
            )
            .map_err(internal_err)?;
        Ok(Json(report))
    }

    /// Automatically apply unambiguous or top-ranked Harper lint suggestions to text.
    #[tool(
        name = "apply_safe_fixes",
        description = "Apply non-overlapping Harper suggestions (single-suggestion lints by default) to produce corrected text and report remaining issues.",
        annotations(read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub fn apply_safe_fixes(
        &self,
        Parameters(params): Parameters<ApplySafeFixesParams>,
    ) -> Result<Json<ApplyFixesReport>, ErrorData> {
        let dict_pb = params.dict_path.as_deref().map(PathBuf::from);
        let report = self
            .engine
            .apply_safe_fixes(
                &params.text,
                params.dialect.as_deref(),
                params.markdown.unwrap_or(true),
                dict_pb.as_deref(),
                &params.extra_words,
                params.auto_apply_first.unwrap_or(false),
            )
            .map_err(internal_err)?;
        Ok(Json(report))
    }

    /// Check whether terms exist in Harper's curated lexicon or the active workspace dictionary.
    #[tool(
        name = "check_words",
        description = "Verify whether candidate words are already known in Harper's curated dictionary or the active .harper-dictionary.txt.",
        annotations(read_only_hint = true, idempotent_hint = true, open_world_hint = false)
    )]
    pub fn check_words(
        &self,
        Parameters(params): Parameters<CheckWordsParams>,
    ) -> Result<Json<CheckWordsReport>, ErrorData> {
        let dict_pb = params.dict_path.as_deref().map(PathBuf::from);
        let report = self
            .engine
            .check_words(&params.words, dict_pb.as_deref())
            .map_err(internal_err)?;
        Ok(Json(report))
    }

    /// Add project-specific words to .harper-dictionary.txt cleanly (deduplicated and sorted).
    #[tool(
        name = "add_dictionary_words",
        description = "Append words to .harper-dictionary.txt while preserving header comments, deduplicating, and sorting alphabetically.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    pub fn add_dictionary_words(
        &self,
        Parameters(params): Parameters<AddDictionaryWordsParams>,
    ) -> Result<Json<AddWordsReport>, ErrorData> {
        let dict_pb = params.dict_path.as_deref().map(PathBuf::from);
        let report = self
            .engine
            .add_dictionary_words(&params.words, dict_pb.as_deref())
            .map_err(internal_err)?;
        Ok(Json(report))
    }
}

#[tool_handler(
    name = "harper-mcp",
    instructions = "Privacy-first offline English grammar and spell checking powered by Automattic's harper-core engine running in-process."
)]
impl rmcp::ServerHandler for HarperMcpServer {}
