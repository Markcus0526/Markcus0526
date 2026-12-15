// src/main.rs
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;

const MODELS_URL: &str = "https://openrouter.ai/api/v1/models";
const RANKINGS_URL: &str = "https://openrouter.ai/rankings";
const MODEL_PREFIX: &str = "https://openrouter.ai/";
const BADGE_PREFIX: &str = "https://img.shields.io/badge/";
const README_PATH: &str = "../README.md";
const START_MARKER: &str = "<!-- AI-TRENDING:START -->";
const END_MARKER: &str = "<!-- AI-TRENDING:END -->";
const TOP_N: usize = 10;
const NEW_DAYS: i64 = 7;
const SUMMARY_CHARS: usize = 110;
const BAR_WIDTH: usize = 12;
const SOFTWARE_CATEGORY: &str = "software";

// Hand-maintained: usage restrictions that OpenRouter's data does not expose.
// Keep every entry sourced, and update POLICY_REVIEWED when the list is rechecked.
const POLICY_REVIEWED: &str = "2026-12-15";

struct PolicyNote {
    id_prefix: &'static str, // models whose id starts with this get the ⚠️ icon
    provider: &'static str,
    models: &'static str,
    limit: &'static str,
    status: &'static str, // "Confirmed" by the provider itself, or "Reported" by the press
    sources: &'static [&'static str],
}

const POLICY_NOTES: &[PolicyNote] = &[
    PolicyNote {
        id_prefix: "anthropic/",
        provider: "Anthropic",
        models: "Claude",
        limit: "Usage policy bars developing attacks on widely used cryptography (AES, RSA, ECC) since Dec 8, 2026; enforced on Opus 5.5, Fable 5.2 and Mythos 5.2. Claude Code on Opus 5.5 is steered away from cloning or reverse engineering specific games; users report wider reverse-engineering refusals, which Anthropic has not confirmed.",
        status: "Confirmed",
        sources: &[
            "https://techcrunch.com/2026/12/08/anthropic-bans-use-of-claude-to-research-vulnerabilities-in-widely-used-encryption/",
            "https://www.tomshardware.com/tech-industry/artificial-intelligence/anthropics-ai-model-is-now-blocking-attempts-at-video-game-recreation-and-cloning-users-also-claim-non-malicious-generic-reverse-engineering-tasks-are-blocked",
        ],
    },
    PolicyNote {
        id_prefix: "openai/",
        provider: "OpenAI",
        models: "GPT",
        limit: "Committed on Dec 5, 2026, in a joint statement with Anthropic, to stronger safeguards that stop its models from helping develop new attacks on widely used cryptography, for all customers.",
        status: "Confirmed",
        sources: &["https://openai.com/index/joint-statement-recent-advances-cryptography/"],
    },
    PolicyNote {
        id_prefix: "google/gemini-4",
        provider: "Google",
        models: "Gemini 4",
        limit: "Full cyber capabilities are limited to vetted defenders through the Fairwind program; the public models run with cyber guardrails. Outlets differ on which Gemini 4 models this covers.",
        status: "Reported",
        sources: &["https://www.forbes.com/sites/janakirammsv/2026/10/30/google-limits-gemini-4-carbon-to-vetted-cyber-defenders/"],
    },
    PolicyNote {
        id_prefix: "tencent/hy4",
        provider: "Tencent",
        models: "Hy4",
        limit: "Tencent says it filtered offensive cybersecurity content out of the training data, which limits offensive cyber capability.",
        status: "Reported",
        sources: &["https://www.analyticsinsight.net/news/tencent-launches-hy4-ai-model-with-restricted-cybersecurity-training-data"],
    },
    PolicyNote {
        id_prefix: "meta/muse",
        provider: "Meta",
        models: "Muse",
        limit: "Trained to refuse requests that assist harmful acts, while supporting defensive security work such as finding flaws in code.",
        status: "Reported",
        sources: &["https://www.helpnetsecurity.com/2026/10/13/meta-muse-wonder-full-models/"],
    },
];

#[derive(Debug, Deserialize)]
struct Model {
    id: String,
    canonical_slug: Option<String>,
    name: String,
    created: i64,
    description: Option<String>,
    context_length: Option<u64>,
    is_open_weight: Option<bool>,
    architecture: Option<Architecture>,
    pricing: Pricing,
    top_provider: Option<TopProvider>,
    #[serde(default)]
    supported_parameters: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Architecture {
    #[serde(default)]
    input_modalities: Vec<String>,
    #[serde(default)]
    output_modalities: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Pricing {
    prompt: Option<String>,
    completion: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TopProvider {
    max_completion_tokens: Option<u64>,
    is_moderated: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct Response {
    data: Vec<Model>,
}

// One row of the weekly leaderboard embedded in the rankings page
#[derive(Debug, Deserialize)]
struct Ranking {
    model_permaslug: String,
    variant: Option<String>,
    #[serde(default)]
    total_prompt_tokens: f64,
    #[serde(default)]
    total_completion_tokens: f64,
    change: Option<f64>, // week-over-week, 0.82 = +82%; missing for models with no prior week
}

// Which models are used for a kind of work, e.g. "software.debugging"
#[derive(Debug, Deserialize)]
struct Task {
    tag: String,
    #[serde(rename = "macroCategory")]
    macro_category: String,
    #[serde(rename = "spendShareOfTotal", default)]
    share_of_total: f64,
    #[serde(default)]
    models: Vec<TaskModel>,
}

#[derive(Debug, Deserialize)]
struct TaskModel {
    model: String, // permaslug, optionally with a ":variant" suffix
    share: f64,
}

#[derive(Debug, Deserialize)]
struct TaskGroup {
    #[serde(default)]
    tasks: Vec<Task>,
}

#[derive(Debug, Deserialize)]
struct TaskSpend {
    spend: TaskGroup,          // tasks with models ranked by money spent
    tokens: Option<TaskGroup>, // same tasks with models ranked by tokens processed
}

#[derive(Debug, Deserialize)]
struct Benchmarks {
    #[serde(rename = "aaData")]
    aa_data: Option<AaData>,
}

#[derive(Debug, Deserialize)]
struct AaData {
    #[serde(rename = "intelligenceIndex", default)]
    intelligence_index: Vec<Score>,
}

#[derive(Debug, Deserialize)]
struct Score {
    permaslug: Option<String>,
    score: Option<f64>,
}

// Everything read from the rankings page; any part may be empty if the page changes
#[derive(Default)]
struct RankingsPage {
    leaderboard: Vec<Ranking>,
    tasks: Vec<Task>,
    volume_tasks: Vec<Task>,
    scores: HashMap<String, f64>, // permaslug -> Artificial Analysis Intelligence Index
}

impl Ranking {
    fn tokens(&self) -> f64 {
        self.total_prompt_tokens + self.total_completion_tokens
    }

    // "meta/muse-ember-1.1-20261208:free"; the default "standard" variant has no suffix
    fn slug(&self) -> String {
        match self.variant.as_deref() {
            Some(variant) if variant != "standard" => format!("{}:{}", self.model_permaslug, variant),
            _ => self.model_permaslug.clone(),
        }
    }

    fn trend_cell(&self) -> String {
        match self.change {
            Some(change) if change >= 0.0 => format!("📈 +{:.0}%", change * 100.0),
            Some(change) => format!("📉 {:.0}%", change * 100.0),
            None => "🆕 new".to_string(),
        }
    }
}

impl Model {
    // "deepseek/deepseek-v4.1-flash" -> "deepseek"
    fn author(&self) -> &str {
        self.id.split('/').next().unwrap_or(&self.id)
    }

    // "openai/gpt-6.3-astra:batch" -> "openai/gpt-6.3-astra"
    fn base_id(&self) -> &str {
        self.id.split(':').next().unwrap_or(&self.id)
    }

    fn is_variant(&self) -> bool {
        self.id.contains(':')
    }

    // "~z-ai/glm-latest" style ids are aliases pointing at another model
    fn is_alias(&self) -> bool {
        self.id.starts_with('~')
    }

    fn is_free(&self) -> bool {
        self.id.ends_with(":free")
    }

    // The provider requires prompts to be screened against its usage policy
    fn is_moderated(&self) -> bool {
        self.top_provider
            .as_ref()
            .is_some_and(|provider| provider.is_moderated == Some(true))
    }

    // The model is covered by an entry in POLICY_NOTES
    fn has_policy_note(&self) -> bool {
        POLICY_NOTES.iter().any(|note| self.id.starts_with(note.id_prefix))
    }

    fn supports(&self, parameter: &str) -> bool {
        self.supported_parameters.iter().any(|p| p == parameter)
    }

    // "DeepSeek: DeepSeek V4.1 Flash" -> ("DeepSeek", "DeepSeek V4.1 Flash")
    fn provider_and_title(&self) -> (String, String) {
        match self.name.split_once(": ") {
            Some((provider, title)) => (escape_cell(provider), escape_cell(title)),
            None => (escape_cell(&capitalize(self.author())), escape_cell(&self.name)),
        }
    }

    fn link(&self) -> String {
        let (_, title) = self.provider_and_title();
        format!("[{}]({}{})", title, MODEL_PREFIX, self.id)
    }

    fn days_old(&self, now: DateTime<Utc>) -> i64 {
        (now.timestamp() - self.created).max(0) / 86_400
    }

    fn is_new(&self, now: DateTime<Utc>) -> bool {
        self.days_old(now) < NEW_DAYS
    }

    // "Dec 14, 2026<br><sub>1d ago</sub>"
    fn released_cell(&self, now: DateTime<Utc>) -> String {
        let date = DateTime::from_timestamp(self.created, 0)
            .map(|date| date.format("%b %d, %Y").to_string())
            .unwrap_or_default();
        let age = match self.days_old(now) {
            0 => "today".to_string(),
            days if days < 60 => format!("{}d ago", days),
            days if days < 365 => format!("{}mo ago", days / 30),
            days => format!("{}y ago", days / 365),
        };

        format!("{}<br><sub>{}</sub>", date, age)
    }

    // "**[title](link)** 🔥<br><sub>first sentence of the description</sub>"
    fn model_cell(&self, now: DateTime<Utc>) -> String {
        let badge = if self.is_new(now) { " 🔥" } else { "" };
        let summary = summarize(self.description.as_deref().unwrap_or_default());

        format!("**{}**{}<br><sub>{}</sub>", self.link(), badge, summary)
    }

    fn provider_cell(&self) -> String {
        let (provider, _) = self.provider_and_title();
        format!("**{}**", provider)
    }

    fn capabilities(&self) -> String {
        let input = |kind: &str| {
            self.architecture
                .as_ref()
                .is_some_and(|architecture| architecture.input_modalities.iter().any(|m| m == kind))
        };
        let output = |kind: &str| {
            self.architecture
                .as_ref()
                .is_some_and(|architecture| architecture.output_modalities.iter().any(|m| m == kind))
        };

        let icons: Vec<&str> = [
            (input("image"), "👁️"),
            (input("audio"), "🎧"),
            (input("video"), "🎬"),
            (output("image"), "🎨"),
            (self.supports("reasoning"), "🧠"),
            (self.supports("tools"), "🛠️"),
            (self.is_open_weight == Some(true), "🔓"),
        ]
        .iter()
        .filter(|(enabled, _)| *enabled)
        .map(|(_, icon)| *icon)
        .collect();

        if icons.is_empty() {
            "💬".to_string()
        } else {
            icons.join(" ")
        }
    }

    // "🚧 ⚠️", or "-" when no restriction is known
    fn restrictions(&self) -> String {
        let icons: Vec<&str> = [(self.is_moderated(), "🚧"), (self.has_policy_note(), "⚠️")]
            .iter()
            .filter(|(enabled, _)| *enabled)
            .map(|(_, icon)| *icon)
            .collect();

        if icons.is_empty() {
            "-".to_string()
        } else {
            icons.join(" ")
        }
    }

    fn price_cell(&self) -> String {
        let input = format_price(&self.pricing.prompt);
        let output = format_price(&self.pricing.completion);

        if input == output && !input.starts_with('$') {
            format!("**{}**", input) // "Free", "varies" or "-"
        } else {
            format!("**{}** in<br>**{}** out", input, output)
        }
    }

    fn max_output(&self) -> String {
        format_tokens(
            self.top_provider
                .as_ref()
                .and_then(|provider| provider.max_completion_tokens),
        )
    }
}

fn escape_cell(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|")
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

// "[Muse Ember](/meta/muse-ember) is fast" -> "Muse Ember is fast"
fn strip_links(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;

    while let Some(open) = rest.find('[') {
        let label_end = rest[open..].find("](").map(|index| open + index);
        let url_end = label_end.and_then(|index| rest[index..].find(')').map(|end| index + end));

        match (label_end, url_end) {
            (Some(label_end), Some(url_end)) => {
                result.push_str(&rest[..open]);
                result.push_str(&rest[open + 1..label_end]);
                rest = &rest[url_end + 1..];
            }
            _ => break,
        }
    }
    result.push_str(rest);

    result
}

// First sentence of the description, safe to put inside a table cell
fn summarize(description: &str) -> String {
    let text: String = escape_cell(&strip_links(description))
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | '*' | '`' | '[' | ']'))
        .collect();
    let sentence = match text.find(". ") {
        Some(end) => &text[..end],
        None => text.trim_end_matches(['.', '…']),
    };

    if sentence.chars().count() > SUMMARY_CHARS {
        let cut: String = sentence.chars().take(SUMMARY_CHARS).collect();
        format!("{}…", cut.trim_end())
    } else {
        sentence.to_string()
    }
}

fn format_tokens(count: Option<u64>) -> String {
    match count {
        Some(count) if count >= 1_000_000 => {
            let millions = format!("{:.2}", count as f64 / 1_000_000.0);
            format!("{}M", millions.trim_end_matches('0').trim_end_matches('.'))
        }
        Some(count) if count >= 1_000 => format!("{:.0}K", count as f64 / 1_000.0),
        Some(count) => count.to_string(),
        None => "-".to_string(),
    }
}

// 86_060_000_000_000 -> "86.1T"
fn format_volume(tokens: f64) -> String {
    if tokens >= 1e12 {
        format!("{:.1}T", tokens / 1e12)
    } else if tokens >= 1e9 {
        format!("{:.1}B", tokens / 1e9)
    } else {
        format!("{:.1}M", tokens / 1e6)
    }
}

// The API returns USD per token as a string; the table shows USD per 1M tokens
fn format_price(per_token: &Option<String>) -> String {
    let per_million = match per_token.as_deref().and_then(|price| price.parse::<f64>().ok()) {
        Some(price) => price * 1_000_000.0,
        None => return "-".to_string(),
    };

    if per_million < 0.0 {
        "varies".to_string() // routers report -1
    } else if per_million == 0.0 {
        "Free".to_string()
    } else if per_million < 0.01 {
        format!("${:.4}", per_million)
    } else {
        let price = format!("{:.3}", per_million);
        format!("${}", price.strip_suffix('0').unwrap_or(&price))
    }
}

fn format_score(score: Option<f64>) -> String {
    match score {
        Some(score) => format!("**{:.0}**", score),
        None => "-".to_string(),
    }
}

// shields.io static badge; "-" and "_" are escaped by doubling, spaces become "_"
fn badge(label: &str, value: &str, color: &str) -> String {
    let encode = |text: &str| text.replace('-', "--").replace('_', "__").replace(' ', "_");

    format!(
        "<img src=\"{}{}-{}-{}?style=for-the-badge\" alt=\"{}: {}\">",
        BADGE_PREFIX,
        encode(label),
        encode(value),
        color,
        label,
        value
    )
}

// "████████░░░░" scaled against the largest value
fn bar(value: f64, max: f64) -> String {
    let filled = if max > 0.0 { (value * BAR_WIDTH as f64 / max).round() as usize } else { 0 };
    let filled = filled.clamp(1, BAR_WIDTH);

    format!("{}{}", "█".repeat(filled), "░".repeat(BAR_WIDTH - filled))
}

fn rank_cell(index: usize) -> String {
    match index {
        0 => "🥇".to_string(),
        1 => "🥈".to_string(),
        2 => "🥉".to_string(),
        _ => (index + 1).to_string(),
    }
}

// "software.code_review" -> "👀 Code Review"
fn task_label(tag: &str) -> String {
    let name = tag.split_once('.').map(|(_, name)| name).unwrap_or(tag);

    match name {
        "implementation" => "⌨️ Development".to_string(),
        "debugging" => "🐞 Debugging".to_string(),
        "code_explanation_documentation" => "🔍 Code Analysis & Docs".to_string(),
        "security_assessment" => "🛡️ Security Assessment".to_string(),
        "code_review" => "👀 Code Review".to_string(),
        "testing_verification" => "🧪 Testing".to_string(),
        "refactoring_optimization" => "♻️ Refactoring".to_string(),
        "architecture_requirements_planning" => "🏗️ Architecture & Planning".to_string(),
        "infrastructure_devops" => "⚙️ DevOps".to_string(),
        "database_sql" => "🗄️ Database & SQL".to_string(),
        other => other.split('_').map(capitalize).collect::<Vec<_>>().join(" "),
    }
}

// Match a rankings-page slug ("author/model-20261208" or "author/model-20261208:free") to a model
fn find_model<'a>(models: &[&'a Model], slug: &str) -> Option<&'a Model> {
    let (permaslug, variant) = match slug.split_once(':') {
        Some((permaslug, variant)) => (permaslug, Some(variant)),
        None => (slug, None),
    };

    models.iter().copied().find(|model| {
        model.canonical_slug.as_deref() == Some(permaslug)
            && model.id.split_once(':').map(|(_, variant)| variant) == variant
    })
}

// Link and provider for a slug that is not in the public models API
fn fallback_link(slug: &str) -> String {
    let name = slug.split_once('/').map(|(_, name)| name).unwrap_or(slug);
    let name = name.split(':').next().unwrap_or(name);

    format!("[{}]({}{})", escape_cell(name), MODEL_PREFIX, slug)
}

fn fallback_provider(slug: &str) -> String {
    format!("**{}**", escape_cell(&capitalize(slug.split('/').next().unwrap_or(slug))))
}

fn short_link(models: &[&Model], slug: &str) -> String {
    match find_model(models, slug) {
        Some(model) => model.link(),
        None => fallback_link(slug),
    }
}

// Model, provider and "capabilities | restrictions" cells for a row that starts from a rankings-page slug
fn identity_cells(model: Option<&Model>, slug: &str, now: DateTime<Utc>) -> (String, String, String) {
    match model {
        Some(model) => (
            model.model_cell(now),
            model.provider_cell(),
            format!("{} | {}", model.capabilities(), model.restrictions()),
        ),
        None => (
            format!("**{}**", fallback_link(slug)),
            fallback_provider(slug),
            "- | -".to_string(),
        ),
    }
}

async fn fetch_models(client: &Client) -> Result<Vec<Model>, Box<dyn std::error::Error>> {
    let response: Response = client
        .get(MODELS_URL)
        .header("User-Agent", "ai-model-trending")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    if response.data.is_empty() {
        return Err("OpenRouter returned no models".into());
    }

    let mut models = response.data;
    models.sort_by(|a, b| b.created.cmp(&a.created));

    Ok(models)
}

// There is no public API for usage rankings, so this reads the data that the rankings
// page ships to the browser inside `self.__next_f.push([1, "..."])` scripts
async fn fetch_rankings_payload(client: &Client) -> Result<String, Box<dyn std::error::Error>> {
    let html = client
        .get(RANKINGS_URL)
        .header("User-Agent", "ai-model-trending")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let push_call = "self.__next_f.push(";
    let mut payload = String::new();

    for (position, _) in html.match_indices(push_call) {
        let arguments = &html[position + push_call.len()..];
        let mut values = serde_json::Deserializer::from_str(arguments).into_iter::<serde_json::Value>();

        if let Some(Ok(value)) = values.next() {
            if let Some(text) = value.get(1).and_then(|chunk| chunk.as_str()) {
                payload.push_str(text);
            }
        }
    }

    Ok(payload)
}

// The payload holds several datasets shaped like `"state":{"data":<json>, ...},"queryKey":["rankings","<name>"`
fn query_data<T: DeserializeOwned>(payload: &str, name: &str) -> Result<T, Box<dyn std::error::Error>> {
    let query_key = format!("\"queryKey\":[\"rankings\",\"{}\"", name);
    let data_key = "\"state\":{\"data\":";

    let end = payload
        .find(&query_key)
        .ok_or_else(|| format!("no \"{}\" data in the rankings page", name))?;
    let start = payload[..end]
        .rfind(data_key)
        .ok_or_else(|| format!("\"{}\" data has an unexpected shape", name))?
        + data_key.len();

    let data = serde_json::Deserializer::from_str(&payload[start..])
        .into_iter::<T>()
        .next()
        .ok_or_else(|| format!("\"{}\" data is empty", name))??;

    Ok(data)
}

fn warn(table: &str, error: Box<dyn std::error::Error>) {
    println!("::warning::Skipping {}: {}", table, error);
}

// Every table built from this page is optional: the rest of the section stays fresh if the page changes
async fn fetch_rankings_page(client: &Client) -> RankingsPage {
    let payload = match fetch_rankings_payload(client).await {
        Ok(payload) => payload,
        Err(error) => {
            warn("all usage tables", error);
            return RankingsPage::default();
        }
    };
    let mut page = RankingsPage::default();

    match query_data::<Vec<Ranking>>(&payload, "models") {
        Ok(mut leaderboard) => {
            leaderboard.sort_by(|a, b| b.tokens().total_cmp(&a.tokens()));
            page.leaderboard = leaderboard;
        }
        Err(error) => warn("the weekly usage table", error),
    }

    match query_data::<TaskSpend>(&payload, "taskSpend") {
        Ok(task_spend) => {
            let software = |group: TaskGroup| -> Vec<Task> {
                group
                    .tasks
                    .into_iter()
                    .filter(|task| task.macro_category == SOFTWARE_CATEGORY && !task.models.is_empty())
                    .collect()
            };

            page.tasks = software(task_spend.spend);
            page.volume_tasks = task_spend.tokens.map(software).unwrap_or_default();
        }
        Err(error) => warn("the development task tables", error),
    }

    match query_data::<Benchmarks>(&payload, "benchmarks") {
        Ok(benchmarks) => {
            page.scores = benchmarks
                .aa_data
                .map(|data| data.intelligence_index)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|entry| Some((entry.permaslug?, entry.score?)))
                .collect();
        }
        Err(error) => warn("intelligence scores", error),
    }

    page
}

fn build_section(models: &[Model], page: &RankingsPage) -> String {
    let now = Utc::now();
    let models: Vec<&Model> = models.iter().filter(|model| !model.is_alias()).collect();
    let plain_ids: HashSet<&str> = models
        .iter()
        .filter(|model| !model.is_variant())
        .map(|model| model.id.as_str())
        .collect();

    // One entry per model: drop ":free" / ":batch" variants when the base model is listed too
    let unique: Vec<&Model> = models
        .iter()
        .filter(|model| !model.is_variant() || !plain_ids.contains(model.base_id()))
        .copied()
        .collect();
    let free: Vec<&Model> = models.iter().filter(|model| model.is_free()).copied().collect();

    let score_of = |model: &Model| -> Option<f64> {
        model
            .canonical_slug
            .as_ref()
            .and_then(|slug| page.scores.get(slug))
            .copied()
    };
    let new_count = unique.iter().filter(|model| model.is_new(now)).count();

    let mut content = String::new();
    content.push_str("## 🤖 AI Models for Developers\n\n");

    // Summary badges
    content.push_str("<div align=\"center\">\n\n");
    content.push_str(&format!(
        "{}\n{}\n{}\n{}\n\n",
        badge("Models tracked", &unique.len().to_string(), "6366f1"),
        badge("Free", &free.len().to_string(), "22c55e"),
        badge("New this week", &new_count.to_string(), "f97316"),
        badge("Updated", &now.format("%Y-%m-%d").to_string(), "64748b")
    ));
    content.push_str(&format!(
        "<sub>Live data from [OpenRouter](https://openrouter.ai/rankings) · refreshed daily · last run {} UTC</sub>\n\n",
        now.format("%Y-%m-%d %H:%M")
    ));
    content.push_str("</div>\n\n");

    // Icon legend, shown before the tables that use it
    content.push_str(
        "> **Capabilities:** 👁️ vision · 🎧 audio · 🎬 video · 🎨 image output · 🧠 reasoning · 🛠️ tool calling · 🔓 open weights · 🔥 released in the last 7 days\n>\n> **Restrictions:** 🚧 moderated · ⚠️ usage limits, see Known Usage Restrictions below · - none known\n>\n> 🚧 **Moderated** means the provider screens prompts against its usage policy and may refuse requests it classifies as harmful or illegal, which can also block legitimate security or reverse-engineering work.\n",
    );
    content.push('\n');

    // Best models for development; skipped when the rankings page could not be read
    if !page.tasks.is_empty() {
        // Share of all software spend = sum over tasks of (share within task x weight of task)
        let total_weight: f64 = page.tasks.iter().map(|task| task.share_of_total).sum();
        let mut dev_share: HashMap<&str, f64> = HashMap::new();

        for task in &page.tasks {
            for entry in &task.models {
                *dev_share.entry(entry.model.as_str()).or_default() +=
                    entry.share * task.share_of_total / total_weight.max(f64::MIN_POSITIVE);
            }
        }

        let mut dev_ranking: Vec<(&str, f64)> = dev_share.into_iter().collect();
        dev_ranking.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        let top_share = dev_ranking.first().map(|(_, share)| *share).unwrap_or(0.0);

        content.push_str("### 🏆 Best Models for Development\n\n");
        content.push_str("| # | Model | Provider | Capabilities | Restrictions | Dev Share | Intelligence | Context | Price / 1M tokens |\n");
        content.push_str("|:-:|-------|:--------:|:------------:|:------------:|:---------:|:------------:|:-------:|:-----------------:|\n");

        for (index, (slug, share)) in dev_ranking.iter().take(TOP_N).enumerate() {
            let model = find_model(&models, slug);
            let (model_cell, provider_cell, capabilities) = identity_cells(model, slug, now);

            content.push_str(&format!(
                "| {} | {} | {} | {} | **{:.1}%**<br>`{}` | {} | {} | {} |\n",
                rank_cell(index),
                model_cell,
                provider_cell,
                capabilities,
                share * 100.0,
                bar(*share, top_share),
                format_score(model.and_then(score_of)),
                model.map(|model| format_tokens(model.context_length)).unwrap_or_else(|| "-".to_string()),
                model.map(|model| model.price_cell()).unwrap_or_else(|| "-".to_string())
            ));
        }

        content.push_str(
            "\n<sub>Dev Share = share of what developers spent on software tasks through OpenRouter over the last 30 days · Intelligence = Artificial Analysis Intelligence Index</sub>\n\n",
        );

        // Top three models per development task
        content.push_str("### 🧑‍💻 Top Models by Development Task\n\n");
        content.push_str("| Task | 🥇 | 🥈 | 🥉 | 💸 Most Volume |\n");
        content.push_str("|------|:--:|:--:|:--:|:--------------:|\n");

        for task in &page.tasks {
            let pick = |entry: Option<&TaskModel>| match entry {
                Some(entry) => format!(
                    "{}<br><sub>{:.0}%</sub>",
                    short_link(&models, &entry.model),
                    entry.share * 100.0
                ),
                None => "-".to_string(),
            };
            let volume_leader = page
                .volume_tasks
                .iter()
                .find(|volume_task| volume_task.tag == task.tag)
                .and_then(|volume_task| volume_task.models.first());

            content.push_str(&format!(
                "| **{}** | {} | {} | {} | {} |\n",
                task_label(&task.tag),
                pick(task.models.first()),
                pick(task.models.get(1)),
                pick(task.models.get(2)),
                pick(volume_leader)
            ));
        }

        content.push_str(
            "\n<sub>🥇🥈🥉 ranked by share of spend on that task over the last 30 days · 💸 Most Volume = the model that processed the most tokens for it, usually the budget pick</sub>\n\n",
        );
    }

    // Free models that can drive coding tools, most used first, then highest scoring, then newest
    let weekly_tokens = |model: &Model| -> Option<f64> {
        page.leaderboard
            .iter()
            .find(|ranking| find_model(&models, &ranking.slug()).is_some_and(|found| found.id == model.id))
            .map(|ranking| ranking.tokens())
    };
    let mut free_coding: Vec<(&Model, Option<f64>, Option<f64>)> = free
        .iter()
        .filter(|model| model.supports("tools"))
        .map(|model| (*model, weekly_tokens(model), score_of(model)))
        .collect();
    free_coding.sort_by(|a, b| {
        b.1.unwrap_or(0.0)
            .total_cmp(&a.1.unwrap_or(0.0))
            .then(b.2.unwrap_or(0.0).total_cmp(&a.2.unwrap_or(0.0)))
            .then(b.0.created.cmp(&a.0.created))
    });

    content.push_str("### 🆓 Best Free Models for Coding\n\n");
    content.push_str("| # | Model | Provider | Capabilities | Restrictions | Intelligence | Tokens / week | Context | Max Output |\n");
    content.push_str("|:-:|-------|:--------:|:------------:|:------------:|:------------:|:-------------:|:-------:|:----------:|\n");

    for (index, (model, tokens, score)) in free_coding.iter().take(TOP_N).enumerate() {
        content.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            rank_cell(index),
            model.model_cell(now),
            model.provider_cell(),
            model.capabilities(),
            model.restrictions(),
            format_score(*score),
            tokens.map(|tokens| format!("**{}**", format_volume(tokens))).unwrap_or_else(|| "-".to_string()),
            format_tokens(model.context_length),
            model.max_output()
        ));
    }

    content.push_str(
        "\n<sub>Free models with tool calling, which coding agents need · ordered by weekly usage (top 20 overall only), then Intelligence score, then release date</sub>\n\n",
    );

    // Most used models; skipped when the rankings page could not be read
    if let Some(top) = page.leaderboard.first() {
        content.push_str("### 📊 Most Used Models This Week\n\n");
        content.push_str("| # | Model | Provider | Capabilities | Restrictions | Tokens / week | Trend | Price / 1M tokens |\n");
        content.push_str("|:-:|-------|:--------:|:------------:|:------------:|:-------------:|:-----:|:-----------------:|\n");

        for (index, ranking) in page.leaderboard.iter().take(TOP_N).enumerate() {
            let slug = ranking.slug();
            let model = find_model(&models, &slug);
            let (model_cell, provider_cell, capabilities) = identity_cells(model, &slug, now);

            content.push_str(&format!(
                "| {} | {} | {} | {} | **{}**<br>`{}` | {} | {} |\n",
                rank_cell(index),
                model_cell,
                provider_cell,
                capabilities,
                format_volume(ranking.tokens()),
                bar(ranking.tokens(), top.tokens()),
                ranking.trend_cell(),
                model.map(|model| model.price_cell()).unwrap_or_else(|| "-".to_string())
            ));
        }

        content.push_str(
            "\n<sub>All use cases, ranked by tokens processed through OpenRouter over the trailing 7 days · trend compares with the 7 days before</sub>\n\n",
        );
    }

    // Newly released models
    content.push_str("### 🆕 Newly Released Models\n\n");
    content.push_str("| # | Model | Provider | Capabilities | Restrictions | Context | Price / 1M tokens | Released |\n");
    content.push_str("|:-:|-------|:--------:|:------------:|:------------:|:-------:|:-----------------:|:--------:|\n");

    for (index, model) in unique.iter().take(TOP_N).enumerate() {
        content.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
            index + 1,
            model.model_cell(now),
            model.provider_cell(),
            model.capabilities(),
            model.restrictions(),
            format_tokens(model.context_length),
            model.price_cell(),
            model.released_cell(now)
        ));
    }

    // Hand-maintained usage restrictions for the models marked ⚠️
    content.push_str("\n### ⚠️ Known Usage Restrictions\n\n");
    content.push_str("| Provider | Models | Restriction | Status | Source |\n");
    content.push_str("|----------|--------|-------------|:------:|:------:|\n");

    for note in POLICY_NOTES {
        let sources: Vec<String> = note
            .sources
            .iter()
            .enumerate()
            .map(|(index, url)| format!("[{}]({})", index + 1, url))
            .collect();

        content.push_str(&format!(
            "| **{}** | {} | {} | {} | {} |\n",
            note.provider,
            note.models,
            note.limit,
            note.status,
            sources.join(" ")
        ));
    }

    content.push_str(&format!(
        "\n<sub>Every hosted provider has an acceptable-use policy that bans clearly illegal use; this table lists specific limits that affect development and security work · Confirmed = stated by the provider, Reported = press coverage only · maintained by hand, last reviewed {}</sub>\n",
        POLICY_REVIEWED
    ));

    content
}

fn update_readme(section: &str) -> Result<(), Box<dyn std::error::Error>> {
    let content = fs::read_to_string(README_PATH)?;
    let block = format!("{}\n{}\n{}", START_MARKER, section, END_MARKER);

    // Replace only what is between the markers so the rest of the README is untouched
    let updated = match (content.find(START_MARKER), content.find(END_MARKER)) {
        (Some(start), Some(end)) if start < end => format!(
            "{}{}{}",
            &content[..start],
            block,
            &content[end + END_MARKER.len()..]
        ),
        _ => format!("{}\n\n{}\n", content.trim_end(), block),
    };

    fs::write(README_PATH, updated)?;

    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::new();
    let models = fetch_models(&client).await?;
    let page = fetch_rankings_page(&client).await;

    update_readme(&build_section(&models, &page))?;

    println!("README.md updated successfully!");
    Ok(())
}
