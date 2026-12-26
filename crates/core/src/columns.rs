use crate::{view, Result, Store};
use malakt_words::say;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Status,
    Priority,
    Assignee,
    Due,
    Updated,
    Estimate,
    Elapsed,
    LastComment,
    Comments,
}

impl Column {
    pub const ALL: [Column; 9] = [
        Column::Status,
        Column::Priority,
        Column::Assignee,
        Column::Due,
        Column::Updated,
        Column::LastComment,
        Column::Comments,
        Column::Estimate,
        Column::Elapsed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Column::Status => say!("状態"),
            Column::Priority => say!("優先度"),
            Column::Assignee => say!("担当"),
            Column::Due => say!("期限"),
            Column::Updated => say!("更新"; "column"),
            Column::Estimate => say!("予想工数"),
            Column::Elapsed => say!("所要時間"),
            Column::LastComment => say!("最後のコメント"),
            Column::Comments => say!("コメント数"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Column::Status => "status",
            Column::Priority => "priority",
            Column::Assignee => "assignee",
            Column::Due => "due",
            Column::Updated => "updated",
            Column::Estimate => "estimate",
            Column::Elapsed => "elapsed",
            Column::LastComment => "last_comment",
            Column::Comments => "comments",
        }
    }

    pub fn of(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    pub fn default_width(self) -> f32 {
        match self {
            Column::Status => 96.,
            Column::Priority => 84.,
            Column::Assignee => 160.,
            Column::Due => 150.,
            Column::Updated => 84.,
            Column::Estimate => 96.,
            Column::Elapsed => 96.,
            Column::LastComment => 240.,
            Column::Comments => 84.,
        }
    }

    pub fn hidden_at_first(self) -> bool {
        matches!(
            self,
            Column::Estimate | Column::Elapsed | Column::LastComment
        )
    }

    pub fn sort(self) -> view::Sort {
        match self {
            Column::Status => view::Sort::Status,
            Column::Priority => view::Sort::Priority,
            Column::Assignee => view::Sort::Assignee,
            Column::Due => view::Sort::Due,
            Column::Updated => view::Sort::Updated,
            Column::Estimate => view::Sort::Estimate,
            Column::Elapsed => view::Sort::Elapsed,
            Column::LastComment => view::Sort::LastComment,
            Column::Comments => view::Sort::Comments,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableColumn {
    pub column: Column,
    pub width: f32,
    pub hidden: bool,
}

impl TableColumn {
    pub fn new(column: Column) -> Self {
        TableColumn {
            column,
            width: column.default_width(),
            hidden: column.hidden_at_first(),
        }
    }
}

pub const COLUMN_MIN: f32 = 56.;
pub const COLUMN_MAX: f32 = 480.;
pub const COLUMNS_SETTING: &str = "table.columns";

pub fn format_columns(columns: &[TableColumn]) -> String {
    columns
        .iter()
        .map(|c| {
            let hidden = if c.hidden { "-" } else { "" };
            format!("{hidden}{}:{}", c.column.key(), c.width)
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub fn parse_columns(saved: &str) -> Vec<TableColumn> {
    let mut columns: Vec<TableColumn> = Vec::new();
    for part in saved.split(',') {
        let (hidden, part) = match part.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, part),
        };
        let (key, width) = part.split_once(':').unwrap_or((part, ""));
        let Some(column) = Column::of(key) else {
            continue;
        };
        if columns.iter().any(|c| c.column == column) {
            continue;
        }
        columns.push(TableColumn {
            column,
            width: width
                .parse::<f32>()
                .map_or(column.default_width(), |w| w.clamp(COLUMN_MIN, COLUMN_MAX)),
            hidden,
        });
    }
    for (i, column) in Column::ALL.into_iter().enumerate() {
        if columns.iter().any(|c| c.column == column) {
            continue;
        }
        let at = Column::ALL[..i]
            .iter()
            .rev()
            .find_map(|prev| columns.iter().position(|c| c.column == *prev))
            .map_or(0, |at| at + 1);
        columns.insert(at, TableColumn::new(column));
    }
    columns
}

pub fn saved(s: &Store) -> Result<Vec<TableColumn>> {
    Ok(parse_columns(
        &s.setting(COLUMNS_SETTING)?.unwrap_or_default(),
    ))
}

pub fn shown(s: &Store) -> Result<Vec<Column>> {
    let columns = saved(s)?.into_iter();
    Ok(columns.filter(|c| !c.hidden).map(|c| c.column).collect())
}

pub fn hide(s: &mut Store, column: Column, hidden: bool) -> Result<()> {
    let mut columns = saved(s)?;
    for c in columns.iter_mut().filter(|c| c.column == column) {
        c.hidden = hidden;
    }
    save(s, &columns)
}

pub fn save(s: &mut Store, columns: &[TableColumn]) -> Result<()> {
    s.set_setting(COLUMNS_SETTING, Some(&format_columns(columns)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_is_hidden_and_shown_again_in_its_place() {
        let mut s = crate::Store::open_in_memory().unwrap();
        hide(&mut s, Column::Due, true).unwrap();
        assert!(shown(&s).unwrap().iter().all(|c| *c != Column::Due));
        hide(&mut s, Column::Due, false).unwrap();
        assert_eq!(
            shown(&s).unwrap(),
            [
                Column::Status,
                Column::Priority,
                Column::Assignee,
                Column::Due,
                Column::Updated,
                Column::Comments
            ]
        );
    }

    #[test]
    fn columns_added_later_go_where_they_belong() {
        let old =
            "updated:84,status:116,priority:84,-assignee:160,due:150,-estimate:96,-elapsed:96";
        let columns = parse_columns(old);
        assert_eq!(
            format_columns(&columns),
            "updated:84,-last_comment:240,comments:84,status:116,priority:84,-assignee:160,\
             due:150,-estimate:96,-elapsed:96"
        );
        assert_eq!(parse_columns(&format_columns(&columns)), columns);
        let fresh: Vec<Column> = parse_columns("").into_iter().map(|c| c.column).collect();
        assert_eq!(fresh, Column::ALL);
    }

    #[test]
    fn every_column_has_its_own_heading() {
        assert_eq!(
            Column::ALL.map(Column::label),
            [
                "状態",
                "優先度",
                "担当",
                "期限",
                "更新",
                "最後のコメント",
                "コメント数",
                "予想工数",
                "所要時間",
            ]
        );
    }
}
