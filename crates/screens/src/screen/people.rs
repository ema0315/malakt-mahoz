use malakt_core::{Id, Person};
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};

use super::{
    field::Put,
    menus::{item, line},
    Ctx,
};

const EVERYWHERE: &str = mark!("すべてのワークスペース");

pub fn people(ctx: &Ctx<'_>) -> Value {
    let rows: Vec<Value> = ctx.people.iter().map(|p| person(ctx, p)).collect();
    json!({ "rows": rows })
}

fn person(ctx: &Ctx<'_>, person: &Person) -> Value {
    let mut row = json!({"id":person.id,"name":person.name,"self":person.is_self});
    if person.is_self {
        return row;
    }
    let put = Put {
        kind: "person",
        id: &person.id,
    };
    let current: Vec<&str> = person
        .workspace_ids
        .iter()
        .map(|id| ctx.root_of(id))
        .collect();
    let name = |id: &str| ctx.space_name(Some(id));
    let shown = match current.as_slice() {
        [] => tell(EVERYWHERE).into(),
        [one] => name(one),
        [first, rest @ ..] => say!("{name} ほか {n}", name = name(first), n = rest.len()),
    };
    let mut menu = vec![item(tell(EVERYWHERE))
        .checked(person.is_global())
        .act(put.act("scope", json!([])))];
    let roots: Vec<_> = ctx
        .workspaces
        .iter()
        .filter(|w| w.parent_id.is_none())
        .collect();
    if !roots.is_empty() {
        menu.push(line());
    }
    menu.extend(roots.into_iter().map(|w| {
        let on = current.contains(&w.id.as_str());
        let mut next: Vec<Id> = current.iter().map(|id| (*id).to_owned()).collect();
        if on {
            next.retain(|id| *id != w.id);
        } else {
            next.push(w.id.clone());
        }
        item(w.name.clone())
            .checked(on)
            .act(put.act("scope", json!(next)))
    }));
    row["scope"] = json!({
        "icon":if person.is_global() { "globe" } else { "folder" },"text":shown,"menu":menu
    });
    row
}
