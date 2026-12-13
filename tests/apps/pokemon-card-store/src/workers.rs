use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Boot {
        props: Inventory,
        sequence: Option<u64>,
    },
}

#[derive(Deserialize)]
struct Inventory {
    stock: Vec<u32>,
}

pub fn catalog_filters_boot(input: &str) -> String {
    let Ok(Request::Boot { props, sequence }) = serde_json::from_str(input) else {
        return json!({"messages": [], "bindings": []}).to_string();
    };
    let available = props.stock.iter().filter(|&&count| count > 0).count();
    let total: u64 = props.stock.iter().copied().map(u64::from).sum();
    let summary = format!(
        "{available} of {} designs in stock · {total} cards",
        props.stock.len()
    );
    json!({
        "messages": [
            {
                "type": "dom_batch",
                "sequence": sequence.unwrap_or(1),
                "transaction_id": "catalog-filters",
                "ops": [
                    { "op": "set_text_by_semantics", "semantics": "worker-status:catalog-filters", "text": "Worker bridge ready" },
                    { "op": "set_text_by_semantics", "semantics": "worker-filter-summary", "text": summary }
                ]
            }
        ],
        "bindings": []
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn boot_counts_available_designs_separately_from_individual_cards() {
        let input = r#"{"type":"boot","sequence":17,"props":{"stock":[4,0,9]}}"#;
        let output: Value = serde_json::from_str(&catalog_filters_boot(input)).unwrap();
        let batch = &output["messages"][0];
        assert_eq!(batch["sequence"], 17);
        assert_eq!(batch["ops"][0]["text"], "Worker bridge ready");
        assert_eq!(batch["ops"][1]["semantics"], "worker-filter-summary");
        assert_eq!(
            batch["ops"][1]["text"],
            "2 of 3 designs in stock · 13 cards"
        );
    }

    #[test]
    fn invalid_boot_does_not_claim_readiness_or_change_the_dom() {
        for input in [
            "{",
            r#"{"type":"boot"}"#,
            r#"{"type":"boot","props":{"stock":[-1]}}"#,
            r#"{"type":"click","props":{"stock":[1]}}"#,
        ] {
            let output: Value = serde_json::from_str(&catalog_filters_boot(input)).unwrap();
            assert_eq!(output, json!({"messages":[],"bindings":[]}));
        }
    }
}
