use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use harper_core::linting::{Lint, LintGroup, Suggestion};
use harper_core::parsers::{Markdown, MarkdownOptions, PlainEnglish};
use harper_core::spell::{Dictionary, FstDictionary, MergedDictionary, MutableDictionary};
use harper_core::{Dialect, DictWordMetadata, Document, Lrc, Span};
use schemars::JsonSchema;
use serde::Serialize;

const DICT_FILENAME: &str = ".harper-dictionary.txt";

struct OrganizedLintPass {
    source: Lrc<[char]>,
    organized: BTreeMap<String, Vec<Lint>>,
    resolved_dict: Option<PathBuf>,
}

/// Embedded, in-process wrapper over Automattic's `harper-core` engine.
#[derive(Clone)]
pub struct HarperEngine {
    curated_dict: Arc<FstDictionary>,
}

impl Default for HarperEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LintItem {
    pub rule: String,
    pub kind: String,
    pub line: usize,
    pub column: usize,
    pub char_start: usize,
    pub char_end: usize,
    pub matched_text: String,
    pub message: String,
    pub suggestions: Vec<String>,
    pub priority: u8,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LintReport {
    pub file_path: Option<String>,
    pub dialect: String,
    pub markdown: bool,
    pub workspace_dict_path: Option<String>,
    pub has_issues: bool,
    pub issues_count: usize,
    pub elapsed_ms: f64,
    pub lints: Vec<LintItem>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AppliedFix {
    pub rule: String,
    pub line: usize,
    pub column: usize,
    pub original: String,
    pub replacement: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ApplyFixesReport {
    pub dialect: String,
    pub markdown: bool,
    pub workspace_dict_path: Option<String>,
    pub original_issues: usize,
    pub fixes_applied: usize,
    pub remaining_issues: usize,
    pub applied_fixes: Vec<AppliedFix>,
    pub fixed_text: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WordStatus {
    pub word: String,
    pub known_case_insensitive: bool,
    pub known_exact_case: bool,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CheckWordsReport {
    pub workspace_dict_path: Option<String>,
    pub results: Vec<WordStatus>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AddWordsReport {
    pub dict_path: String,
    pub added_words: Vec<String>,
    pub already_present: Vec<String>,
    pub total_words: usize,
}

impl HarperEngine {
    /// Initializes the engine and loads Harper's curated FST dictionary once in memory.
    pub fn new() -> Self {
        Self {
            curated_dict: FstDictionary::curated(),
        }
    }

    /// Parses a case-insensitive English dialect name or ISO-style shorthand.
    pub fn parse_dialect(dialect: Option<&str>) -> Result<Dialect> {
        let raw = dialect.unwrap_or("American").trim();
        match raw.to_ascii_lowercase().as_str() {
            "" | "american" | "us" | "en-us" | "en_us" => Ok(Dialect::American),
            "british" | "uk" | "gb" | "en-gb" | "en_gb" => Ok(Dialect::British),
            "australian" | "au" | "en-au" | "en_au" => Ok(Dialect::Australian),
            "canadian" | "ca" | "en-ca" | "en_ca" => Ok(Dialect::Canadian),
            "indian" | "in" | "en-in" | "en_in" => Ok(Dialect::Indian),
            other => Err(anyhow!(
                "Unsupported dialect '{other}'. Supported values: American (us), British (uk), Australian (au), Canadian (ca), Indian (in)."
            )),
        }
    }

    pub fn dialect_name(dialect: Dialect) -> &'static str {
        match dialect {
            Dialect::American => "American",
            Dialect::British => "British",
            Dialect::Australian => "Australian",
            Dialect::Canadian => "Canadian",
            Dialect::Indian => "Indian",
        }
    }

    /// Walks upward from `start_dir` (or current working directory) to locate `.harper-dictionary.txt`.
    pub fn discover_workspace_dict(start_from: Option<&Path>) -> Option<PathBuf> {
        let start_dir = match start_from {
            Some(p) if p.is_file() => p.parent()?.to_path_buf(),
            Some(p) if p.is_dir() => p.to_path_buf(),
            Some(p) => p.parent().map(Path::to_path_buf)?,
            None => std::env::current_dir().ok()?,
        };

        let mut cur: Option<&Path> = Some(&start_dir);
        while let Some(dir) = cur {
            let candidate = dir.join(DICT_FILENAME);
            if candidate.is_file() {
                return Some(candidate);
            }
            cur = dir.parent();
        }
        None
    }

    fn build_dictionary(
        &self,
        start_from: Option<&Path>,
        explicit_dict: Option<&Path>,
        extra_words: &[String],
    ) -> Result<(Arc<MergedDictionary>, Option<PathBuf>)> {
        let resolved_dict = match explicit_dict {
            Some(path) => {
                if !path.is_file() {
                    return Err(anyhow!(
                        "Explicit dictionary file not found: {}",
                        path.display()
                    ));
                }
                Some(path.to_path_buf())
            }
            None => Self::discover_workspace_dict(start_from),
        };

        let mut custom_words: Vec<(Vec<char>, DictWordMetadata)> = Vec::new();

        if let Some(ref dict_path) = resolved_dict {
            let content = fs::read_to_string(dict_path).with_context(|| {
                format!(
                    "Failed to read workspace dictionary {}",
                    dict_path.display()
                )
            })?;
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                custom_words.push((trimmed.chars().collect(), DictWordMetadata::default()));
            }
        }

        for word in extra_words {
            let trimmed = word.trim();
            if !trimmed.is_empty() {
                custom_words.push((trimmed.chars().collect(), DictWordMetadata::default()));
            }
        }

        let mut merged = MergedDictionary::new();
        if !custom_words.is_empty() {
            let mut mutable = MutableDictionary::new();
            mutable.extend_words(custom_words);
            merged.add_dictionary(Arc::new(mutable));
        }
        merged.add_dictionary(self.curated_dict.clone());

        Ok((Arc::new(merged), resolved_dict))
    }

    fn parse_document(
        source: Lrc<[char]>,
        markdown: bool,
        dictionary: &impl Dictionary,
    ) -> Document {
        if markdown {
            let parser = Markdown::new(MarkdownOptions::default());
            Document::new_from_chars(source, &parser, dictionary)
        } else {
            Document::new_from_chars(source, &PlainEnglish, dictionary)
        }
    }

    fn run_organized_lints(
        &self,
        text: &str,
        dialect: Dialect,
        markdown: bool,
        start_from: Option<&Path>,
        explicit_dict: Option<&Path>,
        extra_words: &[String],
    ) -> Result<OrganizedLintPass> {
        let (dictionary, resolved_dict) =
            self.build_dictionary(start_from, explicit_dict, extra_words)?;
        let source: Lrc<[char]> = text.chars().collect();
        let document = Self::parse_document(source.clone(), markdown, dictionary.as_ref());
        let mut group = LintGroup::new_curated(dictionary, dialect);
        let organized = group.organized_lints(&document);
        Ok(OrganizedLintPass {
            source,
            organized,
            resolved_dict,
        })
    }

    /// Lints an in-memory text snippet.
    pub fn lint_text(
        &self,
        text: &str,
        dialect: Option<&str>,
        markdown: bool,
        dict_path: Option<&Path>,
        extra_words: &[String],
    ) -> Result<LintReport> {
        let started = Instant::now();
        let dialect = Self::parse_dialect(dialect)?;
        let OrganizedLintPass {
            source,
            organized,
            resolved_dict,
        } = self.run_organized_lints(text, dialect, markdown, None, dict_path, extra_words)?;

        let lints = collect_sorted_lint_items(&source, &organized);
        let elapsed_ms = (started.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;

        Ok(LintReport {
            file_path: None,
            dialect: Self::dialect_name(dialect).to_owned(),
            markdown,
            workspace_dict_path: resolved_dict.map(|p| p.display().to_string()),
            has_issues: !lints.is_empty(),
            issues_count: lints.len(),
            elapsed_ms,
            lints,
        })
    }

    /// Reads and lints a local file, auto-detecting Markdown mode from its extension.
    pub fn lint_file(
        &self,
        path: &Path,
        dialect: Option<&str>,
        markdown: Option<bool>,
        dict_path: Option<&Path>,
        extra_words: &[String],
    ) -> Result<LintReport> {
        let started = Instant::now();
        let dialect = Self::parse_dialect(dialect)?;
        let content = fs::read_to_string(path)
            .with_context(|| format!("Failed to read file {}", path.display()))?;

        let use_markdown = markdown.unwrap_or_else(|| {
            matches!(
                path.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .as_deref(),
                Some("md" | "markdown" | "mdx")
            )
        });

        let OrganizedLintPass {
            source,
            organized,
            resolved_dict,
        } = self.run_organized_lints(
            &content,
            dialect,
            use_markdown,
            Some(path),
            dict_path,
            extra_words,
        )?;

        let lints = collect_sorted_lint_items(&source, &organized);
        let elapsed_ms = (started.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;

        Ok(LintReport {
            file_path: Some(path.display().to_string()),
            dialect: Self::dialect_name(dialect).to_owned(),
            markdown: use_markdown,
            workspace_dict_path: resolved_dict.map(|p| p.display().to_string()),
            has_issues: !lints.is_empty(),
            issues_count: lints.len(),
            elapsed_ms,
            lints,
        })
    }

    /// Applies unambiguous (or top-ranked, if `auto_apply_first`) suggestions to `text`.
    pub fn apply_safe_fixes(
        &self,
        text: &str,
        dialect: Option<&str>,
        markdown: bool,
        dict_path: Option<&Path>,
        extra_words: &[String],
        auto_apply_first: bool,
    ) -> Result<ApplyFixesReport> {
        let dialect = Self::parse_dialect(dialect)?;
        let OrganizedLintPass {
            source,
            organized,
            resolved_dict,
        } = self.run_organized_lints(text, dialect, markdown, None, dict_path, extra_words)?;

        let original_issues: usize = organized.values().map(Vec::len).sum();
        let mut candidates: Vec<(String, Lint)> = Vec::new();

        for (rule, lints) in organized {
            for lint in lints {
                if lint.suggestions.len() == 1 || (auto_apply_first && !lint.suggestions.is_empty())
                {
                    candidates.push((rule.clone(), lint));
                }
            }
        }

        // Keep only non-overlapping candidates ordered left-to-right.
        candidates.sort_by_key(|(rule, lint)| {
            (lint.span.start, lint.span.end, lint.priority, rule.clone())
        });

        let mut non_overlapping: Vec<(String, Lint)> = Vec::new();
        let mut cursor = 0usize;
        for (rule, lint) in candidates {
            if lint.span.start >= cursor {
                cursor = lint.span.end;
                non_overlapping.push((rule, lint));
            }
        }

        let line_starts = compute_line_starts(&source);
        let mut applied_fixes = Vec::with_capacity(non_overlapping.len());
        let mut edited_chars: Vec<char> = source.to_vec();

        // Apply from end of document backward so earlier character indices remain valid.
        for (rule, lint) in non_overlapping.into_iter().rev() {
            let suggestion = &lint.suggestions[0];
            let (line, column) = offset_to_line_col(&line_starts, lint.span.start);
            let original = lint.get_str(&source);
            let replacement = describe_suggestion_edit(suggestion);
            suggestion.apply(lint.span, &mut edited_chars);
            applied_fixes.push(AppliedFix {
                rule,
                line,
                column,
                original,
                replacement,
            });
        }
        applied_fixes.reverse();

        let fixed_text: String = edited_chars.into_iter().collect();
        let OrganizedLintPass {
            organized: remaining_organized,
            ..
        } =
            self.run_organized_lints(&fixed_text, dialect, markdown, None, dict_path, extra_words)?;
        let remaining_issues: usize = remaining_organized.values().map(Vec::len).sum();

        Ok(ApplyFixesReport {
            dialect: Self::dialect_name(dialect).to_owned(),
            markdown,
            workspace_dict_path: resolved_dict.map(|p| p.display().to_string()),
            original_issues,
            fixes_applied: applied_fixes.len(),
            remaining_issues,
            applied_fixes,
            fixed_text,
        })
    }

    /// Checks whether each word exists in Harper's curated dictionary plus any workspace dictionary.
    pub fn check_words(
        &self,
        words: &[String],
        dict_path: Option<&Path>,
    ) -> Result<CheckWordsReport> {
        let (dictionary, resolved_dict) = self.build_dictionary(None, dict_path, &[])?;
        let results = words
            .iter()
            .map(|word| {
                let trimmed = word.trim();
                WordStatus {
                    word: word.clone(),
                    known_case_insensitive: !trimmed.is_empty()
                        && dictionary.contains_word_str(trimmed),
                    known_exact_case: !trimmed.is_empty()
                        && dictionary.contains_exact_word_str(trimmed),
                }
            })
            .collect();

        Ok(CheckWordsReport {
            workspace_dict_path: resolved_dict.map(|p| p.display().to_string()),
            results,
        })
    }

    /// Adds new words to `.harper-dictionary.txt`, preserving `#` comments, deduplicating, and sorting.
    pub fn add_dictionary_words(
        &self,
        words: &[String],
        dict_path: Option<&Path>,
    ) -> Result<AddWordsReport> {
        let target_path = match dict_path {
            Some(p) => p.to_path_buf(),
            None => {
                Self::discover_workspace_dict(None).unwrap_or_else(|| PathBuf::from(DICT_FILENAME))
            }
        };

        let mut comments: Vec<String> = Vec::new();
        let mut existing_set: BTreeSet<String> = BTreeSet::new();

        if target_path.is_file() {
            let existing = fs::read_to_string(&target_path)
                .with_context(|| format!("Failed to read dictionary {}", target_path.display()))?;
            for line in existing.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('#') {
                    comments.push(line.to_owned());
                } else if !trimmed.is_empty() {
                    existing_set.insert(trimmed.to_owned());
                }
            }
        } else if let Some(parent) = target_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).with_context(|| {
                format!("Failed to create parent directory {}", parent.display())
            })?;
        }

        let mut added_words = Vec::new();
        let mut already_present = Vec::new();

        for word in words {
            let trimmed = word.trim();
            if trimmed.is_empty() {
                continue;
            }
            if existing_set.insert(trimmed.to_owned()) {
                added_words.push(trimmed.to_owned());
            } else {
                already_present.push(trimmed.to_owned());
            }
        }

        let mut sorted_words: Vec<String> = existing_set.into_iter().collect();
        sorted_words.sort_by(|a, b| {
            a.to_ascii_lowercase()
                .cmp(&b.to_ascii_lowercase())
                .then_with(|| a.cmp(b))
        });

        let mut out = String::new();
        for comment in &comments {
            out.push_str(comment);
            out.push('\n');
        }
        for word in &sorted_words {
            out.push_str(word);
            out.push('\n');
        }

        fs::write(&target_path, out)
            .with_context(|| format!("Failed to write dictionary {}", target_path.display()))?;

        Ok(AddWordsReport {
            dict_path: target_path.display().to_string(),
            added_words,
            already_present,
            total_words: sorted_words.len(),
        })
    }
}

fn describe_suggestion_edit(suggestion: &Suggestion) -> String {
    match suggestion {
        Suggestion::ReplaceWith(chars) => chars.iter().collect(),
        Suggestion::InsertAfter(chars) => format!("+{}", chars.iter().collect::<String>()),
        Suggestion::Remove => String::new(),
    }
}

fn compute_line_starts(source: &[char]) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, &ch) in source.iter().enumerate() {
        if ch == '\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn offset_to_line_col(line_starts: &[usize], offset: usize) -> (usize, usize) {
    let line_idx = match line_starts.binary_search(&offset) {
        Ok(exact) => exact,
        Err(insert_pos) => insert_pos.saturating_sub(1),
    };
    let line_start = line_starts[line_idx];
    (line_idx + 1, (offset - line_start) + 1)
}

fn collect_sorted_lint_items(
    source: &[char],
    organized: &BTreeMap<String, Vec<Lint>>,
) -> Vec<LintItem> {
    let line_starts = compute_line_starts(source);
    let mut items = Vec::new();

    for (rule, lints) in organized {
        for lint in lints {
            let Span { start, end, .. } = lint.span;
            let (line, column) = offset_to_line_col(&line_starts, start);
            items.push(LintItem {
                rule: rule.clone(),
                kind: format!("{:?}", lint.lint_kind),
                line,
                column,
                char_start: start,
                char_end: end,
                matched_text: lint.get_str(source),
                message: lint.message.clone(),
                suggestions: lint.suggestions.iter().map(ToString::to_string).collect(),
                priority: lint.priority,
            });
        }
    }

    items.sort_by(|a, b| {
        a.char_start
            .cmp(&b.char_start)
            .then_with(|| a.char_end.cmp(&b.char_end))
            .then_with(|| a.rule.cmp(&b.rule))
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("harper_mcp_{label}_{nanos}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn detects_grammar_error_in_text() {
        let engine = HarperEngine::new();
        let report = engine
            .lint_text(
                "This is a example sentence.",
                Some("American"),
                true,
                None,
                &[],
            )
            .expect("lint text");

        assert!(report.has_issues);
        assert!(report.lints.iter().any(|l| {
            l.rule == "AnA"
                && l.matched_text == "a"
                && l.suggestions.iter().any(|s| s.contains("an"))
        }));
    }

    #[test]
    fn suppresses_custom_words_with_extra_words() {
        let engine = HarperEngine::new();
        let extra = vec![
            "Langflow".to_owned(),
            "WebMCP".to_owned(),
            "OpenRaster".to_owned(),
        ];
        let report = engine
            .lint_text(
                "Langflow uses WebMCP and OpenRaster.",
                Some("American"),
                true,
                None,
                &extra,
            )
            .expect("lint text with custom words");

        assert!(!report.has_issues, "unexpected lints: {:?}", report.lints);
    }

    #[test]
    fn ignores_fenced_code_blocks_in_markdown() {
        let engine = HarperEngine::new();
        let md = "Clean intro sentence.\n\n```rust\nlet x = foobar_qwerty_ident;\n```\n";
        let report = engine
            .lint_text(md, Some("American"), true, None, &[])
            .expect("lint markdown");

        assert!(!report.has_issues, "unexpected lints: {:?}", report.lints);
    }

    #[test]
    fn applies_safe_fixes_cleanly() {
        let engine = HarperEngine::new();
        let res = engine
            .apply_safe_fixes(
                "This is a example.",
                Some("American"),
                true,
                None,
                &[],
                false,
            )
            .expect("apply fixes");

        assert_eq!(res.fixes_applied, 1);
        assert_eq!(res.fixed_text, "This is an example.");
        assert_eq!(res.remaining_issues, 0);
    }

    #[test]
    fn adds_and_deduplicates_dictionary_words_preserving_comments() {
        let engine = HarperEngine::new();
        let dir = unique_temp_dir("dict");
        let dict_path = dir.join(".harper-dictionary.txt");
        fs::write(&dict_path, "# Project Terms\nzeta\n").expect("write initial dict");

        let report = engine
            .add_dictionary_words(
                &["Alpha".to_owned(), "zeta".to_owned(), "Langflow".to_owned()],
                Some(&dict_path),
            )
            .expect("add words");

        assert_eq!(report.added_words, vec!["Alpha", "Langflow"]);
        assert_eq!(report.already_present, vec!["zeta"]);
        assert_eq!(report.total_words, 3);

        let saved = fs::read_to_string(&dict_path).expect("read dict");
        assert_eq!(saved, "# Project Terms\nAlpha\nLangflow\nzeta\n");

        let _ = fs::remove_dir_all(&dir);
    }
}
