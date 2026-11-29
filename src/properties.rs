use maud::{Markup, html};
use serde_json::{Map, Value};

pub fn panel(yaml: &str) -> Markup {
    if yaml.trim().is_empty() {
        return html! {};
    }
    match serde_saphyr::from_str::<Map<String, Value>>(yaml) {
        Ok(fields) => html! {
            @if !fields.is_empty() {
                dl.sb-properties aria-label="Properties" { (rows(&fields)) }
            }
        },
        Err(_) => html! {
            details.sb-properties {
                summary { "YAML source" }
                pre { (yaml) }
            }
        },
    }
}

fn rows(fields: &Map<String, Value>) -> Markup {
    html! {
        @for (key, value) in fields {
            div data-field=(key) {
                dt { (key) }
                dd { (property_value(value, key == "tags")) }
            }
        }
    }
}

fn property_value(value: &Value, tags: bool) -> Markup {
    match value {
        Value::Object(fields) if fields.is_empty() => html! { "{}" },
        Value::Object(fields) => html! {
            details {
                summary { (fields.len()) (if fields.len() == 1 { " field" } else { " fields" }) }
                dl { (rows(fields)) }
            }
        },
        Value::Array(items) if items.is_empty() => html! { "[]" },
        Value::Array(items) => html! {
            div.sb-property-array {
                ul.sb-property-list {
                    @for item in items { li { (property_value(item, tags)) } }
                }
                details.sb-list-toggle {
                    summary aria-label="Toggle list" title="Toggle list" { "🔻" }
                }
            }
        },
        Value::String(text) if text.is_empty() => html! { "\"\"" },
        Value::String(text) if tags => {
            html! { span.tag { (secondbrain::links::property_text(text)) } }
        }
        Value::String(text) => {
            html! { span.sb-property-text { (secondbrain::links::property_text(text)) } }
        }
        scalar => html! { (scalar) },
    }
}
