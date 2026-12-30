use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{AssigneeFilter, ListQuery, Priority, TimeFilter, WorkspaceFilter};
use crate::{Result, Role, Status, Store};

pub const WINDOWS_SETTING: &str = "session.windows";

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptFilters {
    pub status: Option<Status>,
    pub assignee: String,
    pub my_role: Option<String>,
    pub priority: Option<String>,
    pub category: Option<String>,
    pub time: Option<String>,
    pub workspace: String,
}

fn named<T: std::fmt::Debug + Copy>(all: &[T], saved: Option<&str>) -> Option<T> {
    let saved = saved?;
    all.iter().copied().find(|v| format!("{v:?}") == saved)
}

impl KeptFilters {
    pub fn of(query: &ListQuery) -> Self {
        Self {
            status: query.status,
            assignee: match &query.assignee {
                AssigneeFilter::All => "all".into(),
                AssigneeFilter::Me => "me".into(),
                AssigneeFilter::Unassigned => "none".into(),
                AssigneeFilter::Person(id) => format!("p:{id}"),
            },
            my_role: query.my_role.map(|v| format!("{v:?}")),
            priority: query.priority.map(|v| format!("{v:?}")),
            category: query.category.clone(),
            time: query.time.map(|v| format!("{v:?}")),
            workspace: query.workspace.as_str().to_owned(),
        }
    }

    pub fn put(&self, query: &mut ListQuery) {
        query.status = self.status;
        query.assignee = match self.assignee.as_str() {
            "me" => AssigneeFilter::Me,
            "none" => AssigneeFilter::Unassigned,
            other => match other.strip_prefix("p:") {
                Some(id) => AssigneeFilter::Person(id.to_owned()),
                None => AssigneeFilter::All,
            },
        };
        query.my_role = named(&Role::ALL, self.my_role.as_deref());
        query.priority = named(&Priority::ALL, self.priority.as_deref());
        query.category = self.category.clone();
        query.time = named(&TimeFilter::ALL, self.time.as_deref());
        query.workspace = WorkspaceFilter::parse(&self.workspace);
    }
}

impl Store {
    fn kept_windows(&self) -> Result<Vec<Value>> {
        let saved = self.setting(WINDOWS_SETTING)?;
        Ok(saved
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub fn kept_filters(&self) -> Result<KeptFilters> {
        let first = self.kept_windows()?.into_iter().next();
        Ok(first
            .and_then(|window| serde_json::from_value(window).ok())
            .unwrap_or_default())
    }

    pub fn keep_filters(&mut self, filters: &KeptFilters) -> Result<()> {
        let mut windows = self.kept_windows()?;
        if windows.is_empty() {
            windows.push(Value::Object(Map::new()));
        }
        if let (Some(Value::Object(window)), Ok(Value::Object(filters))) =
            (windows.first_mut(), serde_json::to_value(filters))
        {
            window.extend(filters);
        }
        let json = Value::Array(windows).to_string();
        self.set_setting(WINDOWS_SETTING, Some(&json))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_are_kept_in_the_first_window_without_touching_the_rest() {
        let mut store = Store::open_in_memory().unwrap();
        let windows = r#"[{"nav":"all","sort":"Priority"},{"nav":"home"}]"#;
        store.set_setting(WINDOWS_SETTING, Some(windows)).unwrap();
        let query = ListQuery {
            status: Some(Status::ALL[1]),
            assignee: AssigneeFilter::Person("q7k".into()),
            my_role: Some(Role::ALL[0]),
            priority: Some(Priority::High),
            category: Some("m2v".into()),
            time: Some(TimeFilter::Over),
            workspace: WorkspaceFilter::Only("h5r".into()),
            ..Default::default()
        };
        store.keep_filters(&KeptFilters::of(&query)).unwrap();
        let mut back = ListQuery::default();
        store.kept_filters().unwrap().put(&mut back);
        assert_eq!(back, query);
        let saved = store.kept_windows().unwrap();
        assert_eq!(saved[0]["nav"], "all");
        assert_eq!(saved[0]["sort"], "Priority");
        assert_eq!(saved[1], serde_json::json!({"nav": "home"}));
    }
}
