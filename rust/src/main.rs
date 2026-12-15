// src/main.rs
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;

const MODELS_URL: &str = "https://openrouter.ai/api/v1/models";
const MODEL_PREFIX: &str = "https://openrouter.ai/";
const BADGE_PREFIX: &str = "https://img.shields.io/badge/";
const README_PATH: &str = "../README.md";
const START_MARKER: &str = "<!-- AI-TRENDING:START -->";
const END_MARKER: &str = "<!-- AI-TRENDING:END -->";
const TOP_N: usize = 10;
const NEW_DAYS: i64 = 7;
const SUMMARY_CHARS: usize = 110;
const BAR_WIDTH: usize = 12;

#[derive(Debug, Deserialize)]
struct Model {
    id: String,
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
}

#[derive(Debug, Deserialize)]
struct Response {
    data: Vec<Model>,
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

    fn released(&self) -> String {
        DateTime::from_timestamp(self.created, 0)
            .map(|date| date.format("%Y-%m-%d").to_string())
            .unwrap_or_default()
    }

    // "Dec 14<br><sub>1d ago</sub>"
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
        let supports = |parameter: &str| self.supported_parameters.iter().any(|p| p == parameter);

        let icons: Vec<&str> = [
            (input("image"), "👁️"),
            (input("audio"), "🎧"),
            (input("video"), "🎬"),
            (output("image"), "🎨"),
            (supports("reasoning"), "🧠"),
            (supports("tools"), "🛠️"),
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
fn bar(value: usize, max: usize) -> String {
    let filled = ((value * BAR_WIDTH) as f64 / max.max(1) as f64).round() as usize;
    let filled = filled.clamp(1, BAR_WIDTH);

    format!("{}{}", "█".repeat(filled), "░".repeat(BAR_WIDTH - filled))
}

async fn fetch_models() -> Result<Vec<Model>, Box<dyn std::error::Error>> {
    let client = Client::new();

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

struct Provider<'a> {
    name: String,
    models: usize,
    free: usize,
    open_weight: usize,
    latest: &'a Model,
}

fn build_section(models: &[Model]) -> String {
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

    // Grouped by display name so "meta" and "meta-llama" count as one provider;
    // models are newest first, so the first one seen is the latest
    let mut providers: Vec<Provider> = Vec::new();
    let mut provider_index: HashMap<String, usize> = HashMap::new();

    for model in unique.iter().filter(|model| model.author() != "openrouter") {
        let (name, _) = model.provider_and_title();
        let index = *provider_index.entry(name.clone()).or_insert_with(|| {
            providers.push(Provider { name, models: 0, free: 0, open_weight: 0, latest: model });
            providers.len() - 1
        });

        providers[index].models += 1;
        if model.is_open_weight == Some(true) {
            providers[index].open_weight += 1;
        }
    }
    for model in &free {
        let (name, _) = model.provider_and_title();
        if let Some(&index) = provider_index.get(&name) {
            providers[index].free += 1;
        }
    }
    providers.sort_by(|a, b| b.models.cmp(&a.models));

    let new_count = unique.iter().filter(|model| model.is_new(now)).count();

    let mut content = String::new();
    content.push_str("## 🤖 AI Model Trending\n\n");

    // Summary badges
    content.push_str("<div align=\"center\">\n\n");
    content.push_str(&format!(
        "{}\n{}\n{}\n{}\n{}\n\n",
        badge("Models", &unique.len().to_string(), "6366f1"),
        badge("Providers", &providers.len().to_string(), "0ea5e9"),
        badge("Free", &free.len().to_string(), "22c55e"),
        badge("New this week", &new_count.to_string(), "f97316"),
        badge("Updated", &now.format("%Y-%m-%d").to_string(), "64748b")
    ));
    content.push_str(&format!(
        "<sub>Live data from [OpenRouter](https://openrouter.ai/models) · refreshed daily · last run {} UTC</sub>\n\n",
        now.format("%Y-%m-%d %H:%M")
    ));
    content.push_str("</div>\n\n");

    // Newly released models
    content.push_str("### 🆕 Newly Released Models\n\n");
    content.push_str("| # | Model | Provider | Capabilities | Context | Price / 1M tokens | Released |\n");
    content.push_str("|:-:|-------|:--------:|:------------:|:-------:|:-----------------:|:--------:|\n");

    for (index, model) in unique.iter().take(TOP_N).enumerate() {
        content.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            index + 1,
            model.model_cell(now),
            model.provider_cell(),
            model.capabilities(),
            format_tokens(model.context_length),
            model.price_cell(),
            model.released_cell(now)
        ));
    }

    // Free models
    content.push_str("\n### 🆓 Latest Free Models\n\n");
    content.push_str("| # | Model | Provider | Capabilities | Context | Max Output | Released |\n");
    content.push_str("|:-:|-------|:--------:|:------------:|:-------:|:----------:|:--------:|\n");

    for (index, model) in free.iter().take(TOP_N).enumerate() {
        content.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            index + 1,
            model.model_cell(now),
            model.provider_cell(),
            model.capabilities(),
            format_tokens(model.context_length),
            model.max_output(),
            model.released_cell(now)
        ));
    }

    // Providers ranked by catalog size
    let max_models = providers.first().map(|provider| provider.models).unwrap_or(1);

    content.push_str("\n### 🏢 Most Active Providers\n\n");
    content.push_str("| # | Provider | Models | Share | 🆓 Free | 🔓 Open | Latest Model |\n");
    content.push_str("|:-:|----------|--------|:-----:|:------:|:------:|--------------|\n");

    for (index, provider) in providers.iter().take(TOP_N).enumerate() {
        let medal = match index {
            0 => "🥇".to_string(),
            1 => "🥈".to_string(),
            2 => "🥉".to_string(),
            _ => (index + 1).to_string(),
        };

        content.push_str(&format!(
            "| {} | **{}** | `{}` {} | {:.1}% | {} | {} | {}<br><sub>{}</sub> |\n",
            medal,
            provider.name,
            bar(provider.models, max_models),
            provider.models,
            provider.models as f64 * 100.0 / unique.len() as f64,
            provider.free,
            provider.open_weight,
            provider.latest.link(),
            provider.latest.released()
        ));
    }

    content.push_str(
        "\n<sub>👁️ vision · 🎧 audio · 🎬 video · 🎨 image output · 🧠 reasoning · 🛠️ tool calling · 🔓 open weights · 🔥 released in the last 7 days</sub>\n",
    );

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
    let models = fetch_models().await?;

    update_readme(&build_section(&models))?;

    println!("README.md updated successfully!");
    Ok(())
}
