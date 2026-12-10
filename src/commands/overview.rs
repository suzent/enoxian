//! Read-only commands run with no `--circle` while several circles are
//! running: the same query against each circle, shown grouped by circle.
use std::future::Future;

use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::resolve::CircleRef;

/// A circle and its per-circle API base URL.
#[derive(Debug, Clone)]
pub struct Scoped {
    pub circle: CircleRef,
    pub base: String,
}

/// Run `fetch` against every circle at once. A circle that fails keeps its
/// error; the others still answer.
pub async fn fetch_all<F, Fut>(circles: &[Scoped], fetch: F) -> Vec<(CircleRef, Result<Value>)>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    let answers = futures::future::join_all(circles.iter().map(|c| fetch(c.base.clone()))).await;
    circles
        .iter()
        .map(|c| c.circle.clone())
        .zip(answers)
        .collect()
}

/// `--json` output: one entry per circle id, carrying its name and either
/// `data` or `error`.
pub fn to_json(results: &[(CircleRef, Result<Value>)]) -> Value {
    let mut out = Map::new();
    for (circle, result) in results {
        let entry = match result {
            Ok(data) => json!({"circle_name": circle.circle_name, "data": data}),
            Err(error) => json!({"circle_name": circle.circle_name, "error": format!("{error:#}")}),
        };
        out.insert(circle.circle_id.clone(), entry);
    }
    Value::Object(out)
}

/// The heading printed above each circle's section.
pub fn heading(circle: &CircleRef) -> String {
    format!(
        "◆ {}  ({})",
        circle.circle_name,
        short_id(&circle.circle_id)
    )
}

/// Print every circle's section: its heading, then `render` or its error.
pub fn print_grouped(results: &[(CircleRef, Result<Value>)], render: impl Fn(&Value)) {
    for (index, (circle, result)) in results.iter().enumerate() {
        if index > 0 {
            println!();
        }
        println!("{}", heading(circle));
        match result {
            Ok(value) => render(value),
            Err(error) => println!("  ✗ {error:#}"),
        }
    }
}

/// Print `results` as JSON or grouped text.
pub fn print(
    results: &[(CircleRef, Result<Value>)],
    json: bool,
    render: impl Fn(&Value),
) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(&to_json(results))?);
    } else {
        print_grouped(results, render);
    }
    Ok(())
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle(id: &str, name: &str) -> CircleRef {
        CircleRef {
            circle_id: id.into(),
            circle_name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn json_is_keyed_by_circle_id_and_keeps_errors_apart() {
        let results = vec![
            (circle("aaa-111", "Work"), Ok(json!([{"task_id": "t1"}]))),
            (
                circle("bbb-222", "Home"),
                Err(anyhow::anyhow!("circle is not running")),
            ),
        ];
        assert_eq!(
            to_json(&results),
            json!({
                "aaa-111": {"circle_name": "Work", "data": [{"task_id": "t1"}]},
                "bbb-222": {"circle_name": "Home", "error": "circle is not running"},
            })
        );
    }

    #[test]
    fn heading_shows_name_and_short_id() {
        let c = circle("0123456789abcdef", "Work");
        assert_eq!(heading(&c), "◆ Work  (01234567)");
        assert_eq!(heading(&circle("abc", "Tiny")), "◆ Tiny  (abc)");
    }

    #[tokio::test]
    async fn one_failing_circle_does_not_hide_the_others() {
        let circles = vec![
            Scoped {
                circle: circle("aaa", "Work"),
                base: "ok".into(),
            },
            Scoped {
                circle: circle("bbb", "Home"),
                base: "down".into(),
            },
        ];
        let results = fetch_all(&circles, |base| async move {
            match base.as_str() {
                "ok" => Ok(json!(1)),
                _ => anyhow::bail!("unreachable"),
            }
        })
        .await;
        assert_eq!(results[0].0.circle_name, "Work");
        assert_eq!(results[0].1.as_ref().unwrap(), &json!(1));
        assert!(results[1].1.is_err());
    }
}
