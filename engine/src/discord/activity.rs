use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Button {
    label: String,
    url: String,
}

impl Button {
    fn validate(&self) -> Result<()> {
        text("button label", &self.label, 32)?;
        let valid = self.url.chars().count() <= 512
            && !self.url.contains('\\')
            && !self
                .url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            && self
                .url
                .split_once("://")
                .is_some_and(|(_, rest)| !rest.is_empty() && !rest.starts_with('/'))
            && url::Url::parse(&self.url).is_ok_and(|url| {
                matches!(url.scheme(), "https" | "http")
                    && url.has_host()
                    && url.username().is_empty()
                    && url.password().is_none()
            });
        ensure!(
            valid,
            "invalid Discord button URL: expected an absolute HTTP(S) link of at most 512 characters without credentials"
        );
        Ok(())
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Activity {
    details: Option<String>,
    state: Option<String>,
    large_image: Option<String>,
    large_text: Option<String>,
    small_image: Option<String>,
    small_text: Option<String>,
    start_timestamp: Option<u64>,
    end_timestamp: Option<u64>,
    buttons: Vec<Button>,
}

fn text(field: &str, value: &str, limit: usize) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.chars().count() <= limit
            && !value.chars().any(char::is_control),
        "invalid Discord {field}: expected 1–{limit} printable characters"
    );
    Ok(())
}

pub(super) fn parse(input: &Value) -> Result<Value> {
    let a: Activity = serde_json::from_value(input.clone())?;
    let mut result = json!({});
    for (field, value) in [("details", a.details), ("state", a.state)] {
        if let Some(s) = value {
            text(field, &s, 128)?;
            result[field] = Value::String(s);
        }
    }
    let mut assets = json!({});
    for (size, key, label) in [
        ("large", a.large_image, a.large_text),
        ("small", a.small_image, a.small_text),
    ] {
        ensure!(
            key.is_some() || label.is_none(),
            "Discord {size} text requires a matching image"
        );
        if let Some(image) = key {
            ensure!(
                !image.is_empty()
                    && image.len() <= 128
                    && image
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
                "Discord {size} image must be an asset key"
            );
            assets[format!("{size}_image")] = Value::String(image.to_ascii_lowercase());
        }
        if let Some(label) = label {
            text(size, &label, 128)?;
            assets[format!("{size}_text")] = Value::String(label);
        }
    }
    if assets != json!({}) {
        result["assets"] = assets;
    }

    if !a.buttons.is_empty() {
        ensure!(a.buttons.len() <= 2, "Discord supports at most two buttons");
        for button in &a.buttons {
            button.validate()?;
        }
        result["buttons"] = serde_json::to_value(a.buttons)?;
    }

    // Script clocks use milliseconds (Date.now). Desktop RPC takes Unix seconds.
    if let (Some(start), Some(end)) = (a.start_timestamp, a.end_timestamp) {
        ensure!(
            end / 1000 > start / 1000,
            "Discord end time must be after start time"
        );
    }
    for (name, time) in [("start", a.start_timestamp), ("end", a.end_timestamp)] {
        if let Some(ms) = time {
            ensure!(
                (1000..=9_007_199_254_740_991).contains(&ms),
                "invalid Discord timestamp"
            );
            result["timestamps"][name] = json!(ms / 1000);
        }
    }
    ensure!(
        result != json!({}),
        "use clearActivity to remove Discord Rich Presence"
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_buttons_keep_order_and_validate_each_link() -> Result<()> {
        let label = "é".repeat(32);
        let prefix = "https://example.org/";
        let url = format!("{prefix}{}", "a".repeat(512 - prefix.len()));
        let first = json!({"label":label,"url":url});
        let second = json!({"label":"Visit","url":"https://example.com/a?b=c&d=e#f"});
        for buttons in [json!([first]), json!([first, second])] {
            let value = json!({"state":"Playing","buttons":buttons});
            assert_eq!(parse(&value)?, value);
        }
        assert_eq!(
            parse(&json!({"state":"Here","buttons":[]}))?,
            json!({"state":"Here"})
        );
        for buttons in [
            json!([first, second, first]),
            json!([first, {"label":"", "url":url}]),
            json!([{"label":"x".repeat(33),"url":url}]),
            json!([{"label":"a\nb","url":url}]),
            json!([{"label":"x","url":format!("{url}a")}]),
            json!([{"label":"x","url":url,"extra":true}]),
            json!([{"label":"Play"}]),
            json!(["no URL"]),
        ] {
            assert!(parse(&json!({"details":"Playing","buttons":buttons})).is_err());
        }
        for invalid in [
            "",
            "/local",
            "javascript:alert(1)",
            "file:///test",
            "https:",
            "https:///path",
            "https://user:pass@example.org",
            "https://bad host/",
            "https://x/\n",
        ] {
            assert!(parse(&json!({"buttons":[{"label":"Site","url":invalid}]})).is_err());
        }
        Ok(())
    }

    #[test]
    fn converts_assets_and_millisecond_timestamps() -> Result<()> {
        assert_eq!(
            parse(
                &json!({"details":"Exploring","state":"Act II","largeImage":"Map_02",
            "largeText":"Market","smallImage":"hero","startTimestamp":1_702_000_000_750_u64,
            "endTimestamp":1_702_000_030_750_u64})
            )?,
            json!({
                    "details":"Exploring","state":"Act II",
                    "assets":{"large_image":"map_02","large_text":"Market","small_image":"hero"},
                    "timestamps":{"start":1_702_000_000,"end":1_702_000_030}
            })
        );
        Ok(())
    }
    #[test]
    fn rejects_empty_or_unrecognized_fields_and_external_images() {
        for value in [
            json!({}),
            json!({"details":"x".repeat(129)}),
            json!({"state":"\n"}),
            json!({"largeText":"missing key"}),
            json!({"smallImage":"https://example.com/image.png"}),
            json!({"state":"Valid","client_id":"123"}),
            json!({"startTimestamp":4000,"endTimestamp":3000}),
        ] {
            assert!(parse(&value).is_err());
        }
    }
}
