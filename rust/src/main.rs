// src/main.rs
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;

const MODELS_URL: &str = "https://openrouter.ai/api/v1/models";
const MODEL_PREFIX: &str = "https://openrouter.ai/";
const README_PATH: &str = "../README.md";
const START_MARKER: &str = "<!-- AI-TRENDING:START -->";
const END_MARKER: &str = "<!-- AI-TRENDING:END -->";
const TOP_N: usize = 10;

#[derive(Debug, Deserialize)]
struct Model {
    id: String,
    name: String,
    created: i64,
    context_length: Option<u64>,
    architecture: Option<Architecture>,
    pricing: Pricing,
}

#[derive(Debug, Deserialize)]
struct Architecture {
    #[serde(default)]
    input_modalities: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Pricing {
    prompt: Option<String>,
    completion: Option<String>,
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

    fn released(&self) -> String {
        DateTime::from_timestamp(self.created, 0)
            .map(|date| date.format("%Y-%m-%d").to_string())
            .unwrap_or_default()
    }

    fn modalities(&self) -> String {
        self.architecture
            .as_ref()
            .map(|architecture| architecture.input_modalities.join(", "))
            .unwrap_or_default()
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

fn format_context(length: Option<u64>) -> String {
    match length {
        Some(length) if length >= 1_000_000 => {
            let millions = format!("{:.2}", length as f64 / 1_000_000.0);
            format!("{}M", millions.trim_end_matches('0').trim_end_matches('.'))
        }
        Some(length) if length >= 1_000 => format!("{:.0}K", length as f64 / 1_000.0),
        Some(length) => length.to_string(),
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

fn build_section(models: &[Model]) -> String {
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

    let mut content = String::new();
    content.push_str(&format!(
        "## 🤖 AI Model Trending ({} UTC)\n\n",
        Utc::now().format("%Y-%m-%d %H:%M:%S")
    ));
    content.push_str(&format!(
        "Tracking **{}** models on [OpenRouter](https://openrouter.ai/models).\n\n",
        unique.len()
    ));

    // Newly released models
    content.push_str("### 🆕 Newly Released Models\n\n");
    content.push_str("| Model | Provider | Released | Context | Input $/1M | Output $/1M |\n");
    content.push_str("|-------|----------|----------|---------|------------|-------------|\n");

    for model in unique.iter().take(TOP_N) {
        let (provider, _) = model.provider_and_title();
        content.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            model.link(),
            provider,
            model.released(),
            format_context(model.context_length),
            format_price(&model.pricing.prompt),
            format_price(&model.pricing.completion)
        ));
    }

    // Free models
    content.push_str("\n### 🆓 Latest Free Models\n\n");
    content.push_str("| Model | Provider | Released | Context | Input |\n");
    content.push_str("|-------|----------|----------|---------|-------|\n");

    for model in models.iter().filter(|model| model.is_free()).take(TOP_N) {
        let (provider, _) = model.provider_and_title();
        content.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            model.link(),
            provider,
            model.released(),
            format_context(model.context_length),
            model.modalities()
        ));
    }

    // Providers ranked by catalog size; models are newest first, so the first one seen is the latest
    // Grouped by display name so "meta" and "meta-llama" count as one provider
    let mut providers: Vec<(String, usize, &Model)> = Vec::new();
    let mut provider_index: HashMap<String, usize> = HashMap::new();

    for model in unique.iter().filter(|model| model.author() != "openrouter") {
        let (provider, _) = model.provider_and_title();
        match provider_index.get(&provider) {
            Some(&index) => providers[index].1 += 1,
            None => {
                provider_index.insert(provider.clone(), providers.len());
                providers.push((provider, 1, model));
            }
        }
    }
    providers.sort_by(|a, b| b.1.cmp(&a.1));

    content.push_str("\n### 🏢 Most Active Providers\n\n");
    content.push_str("| Provider | Models | Latest Model | Released |\n");
    content.push_str("|----------|--------|--------------|----------|\n");

    for (provider, count, latest) in providers.iter().take(TOP_N) {
        content.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            provider,
            count,
            latest.link(),
            latest.released()
        ));
    }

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
