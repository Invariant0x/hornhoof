//! What every agent is told of the project's goal.

use serde_json::Value;

pub(super) fn compile(member: &Value) -> Result<String, &'static str> {
    if member["kind"] != "agent" {
        return Ok(String::new());
    }
    let records = app_platform::documents::read_records(&["shared/goals"]);
    let records = records.ok_or("the goal cannot be read")?;
    Ok(of(records.values.get("shared/goals").unwrap_or(&Value::Null)))
}

fn of(goal: &Value) -> String {
    // A goal still being talked over is not yet the project's.
    if goal["confirmed"] == false {
        return String::new();
    }
    let said = |key: &str| goal[key].as_str().map(str::trim).filter(|s| !s.is_empty());
    let title = said("title").map(|title| format!("Goal of the project: {title}"));
    let result = said("result").map(|result| format!("Expected result: {result}"));
    [title, result].into_iter().flatten().collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_goal_and_its_expected_result_and_nothing_of_an_empty_one() {
        let goal = json!({ "title": "Shop", "result": " It sells " });
        assert_eq!(of(&goal), "Goal of the project: Shop\nExpected result: It sells");
        assert_eq!(of(&Value::Null), "");
        assert_eq!(of(&json!({ "title": "Shop", "confirmed": false })), "");
    }
}
