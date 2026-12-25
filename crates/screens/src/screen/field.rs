use serde_json::{json, Value};

use super::menus::Entry;

pub struct Put<'a> {
    pub kind: &'a str,
    pub id: &'a str,
}

impl Put<'_> {
    pub fn act(&self, key: &str, value: impl Into<Value>) -> Value {
        json!({"act":"put","kind":self.kind,"id":self.id,"key":key,"value":value.into()})
    }

    fn typed(&self, look: &str, id: &str, name: &str, value: &str, hint: &str) -> Value {
        json!({
            "id":id,"name":name,"look":look,"value":value,"hint":hint,
            "put":{"kind":self.kind,"id":self.id}
        })
    }

    pub fn text(&self, id: &str, name: &str, value: &str, hint: &str) -> Value {
        self.typed("text", id, name, value, hint)
    }

    pub fn area(&self, id: &str, name: &str, value: &str, hint: &str) -> Value {
        self.typed("area", id, name, value, hint)
    }

    pub fn add(&self, id: &str, name: &str, look: &str, rows: Vec<Value>, hint: &str) -> Value {
        json!({
            "id":id,"name":name,"look":look,"rows":rows,"hint":hint,
            "put":{"kind":self.kind,"id":self.id}
        })
    }
}

pub fn menu(id: &str, name: &str, icon: &str, text: impl Into<String>, menu: Vec<Entry>) -> Value {
    let text: String = text.into();
    json!({"id":id,"name":name,"look":"menu","icon":icon,"text":text,"menu":menu})
}
