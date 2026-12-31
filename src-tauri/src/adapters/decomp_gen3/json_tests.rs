use std::time::{Duration, Instant};

use serde_json::json;

use super::*;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn value(&mut self, depth: usize) -> Value {
        const TEXTS: [&str; 6] = ["", "a,b", "}{][", "q\"\\", "é\u{1F98B}\n", "\"x\": 1,"];
        match self.roll(if depth == 0 { 5 } else { 7 }) {
            0 => Value::Null,
            1 => json!(self.roll(2) == 0),
            2 => json!(self.roll(5000) as i64 - 2500),
            3 => json!(self.roll(5000) as f64 / 8.0),
            4 => json!(TEXTS[self.roll(TEXTS.len())]),
            5 => (0..self.roll(4)).map(|_| self.value(depth - 1)).collect(),
            _ => self.object(depth - 1),
        }
    }

    fn object(&mut self, depth: usize) -> Value {
        const KEYS: [&str; 6] = ["x", "y", "a\"b", "{", "é", "list"];
        let count = self.roll(5);
        let members = (0..count).map(|_| (KEYS[self.roll(6)].to_string(), self.value(depth)));
        Value::Object(members.collect::<Vec<_>>().into_iter().collect())
    }

    /// Any legal amount of space between two parts.
    fn gap(&mut self) -> &'static str {
        ["", "", " ", "\n", "\r\n\t", "\n    "][self.roll(6)]
    }

    fn write(&mut self, value: &Value, out: &mut String) {
        let (open, close, items): (_, _, Vec<_>) = match value {
            Value::Array(items) => ('[', ']', items.iter().map(|v| (None, v)).collect()),
            Value::Object(map) => ('{', '}', map.iter().map(|(k, v)| (Some(k), v)).collect()),
            _ => return out.push_str(&value.to_string()),
        };
        out.push(open);
        out.push_str(self.gap());
        for (n, (key, value)) in items.into_iter().enumerate() {
            if n > 0 {
                out.push(',');
                out.push_str(self.gap());
            }
            if let Some(key) = key {
                out.push_str(&quoted(key));
                out.push_str(self.gap());
                out.push(':');
                out.push_str(self.gap());
            }
            self.write(value, out);
            out.push_str(self.gap());
        }
        out.push(close);
    }
}

/// The parts of `text` before and after what changed.
fn kept(before: &str, after: &str) -> usize {
    let same = |a: &mut dyn Iterator<Item = (u8, u8)>| a.take_while(|(x, y)| x == y).count();
    let start = same(&mut before.bytes().zip(after.bytes()));
    let end = same(&mut before.bytes().rev().zip(after.bytes().rev()));
    (start + end).min(before.len()).min(after.len())
}

#[test]
fn an_edit_means_the_same_as_changing_the_parsed_value() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let mut want = json!({"first": dice.value(2), "list": [], "last": dice.value(2)});
        want["list"] = (0..dice.roll(4)).map(|_| dice.object(2)).collect();
        let mut text = String::new();
        dice.write(&want, &mut text);
        let json = Json {
            path: "a.json",
            text: &text,
        };
        let root = json.root().expect("valid");
        let list = root.raw("list").expect("list");
        let items = json.array(list).expect("array");
        let mut edits = Edits::default();
        let new = dice.value(1);
        match dice.roll(4) {
            0 => {
                json.append(&mut edits, list, &[("k", new.clone()), ("a\"b", json!(1))])
                    .expect("append");
                let items = want["list"].as_array_mut().expect("array");
                items.push(json!({"k": new, "a\"b": 1}));
            }
            1 if !items.is_empty() => {
                let n = dice.roll(items.len());
                json.remove(&mut edits, list, n).expect("remove");
                want["list"].as_array_mut().expect("array").remove(n);
            }
            2 if items.iter().any(|i| i.contains(':')) => {
                let n = items.iter().position(|i| i.contains(':')).expect("item");
                let item = json.object(items[n]).expect("object");
                json.set(&mut edits, &item, "x", &new).expect("set");
                want["list"][n]["x"] = new;
            }
            _ => {
                json.set(&mut edits, &root, "last", &new).expect("set");
                want["last"] = new;
            }
        }
        let after = edits.apply(&text).expect("apply");
        let got: Value =
            serde_json::from_str(&after).unwrap_or_else(|e| panic!("{e}\n{text}\n{after}"));
        assert_eq!(got, want, "{text}\n{after}");
        if after.len() >= text.len() && dice.roll(4) == 0 {
            // Only one span changed, so the rest is still there at both ends.
            assert!(kept(&text, &after) + 256 >= text.len(), "{text}\n{after}");
        }
    }
}

#[test]
fn a_key_given_twice_is_refused() {
    let json = Json {
        path: "a.json",
        text: "{\n\"x\": 1,\n\"x\": 2}",
    };
    let problems = json.root().err().expect("refused");
    assert_eq!(problems[0].code, "MALFORMED_JSON");
    assert_eq!(problems[0].constraints["line"], "3");
}

#[test]
fn awkward_json_takes_time_in_step_with_its_size() {
    let deep = format!(
        "{{\"list\": {}1{}}}",
        "[".repeat(2_000_000),
        "]".repeat(2_000_000)
    );
    let wide = format!("{{\"list\": [{}{{}}]}}", "{\"a\": 1},".repeat(400_000));
    let blank = format!("{{\"list\": [{{\"a\":1}}{}]}}", "\n".repeat(4_000_000));
    for text in [&deep, &wide, &blank] {
        let started = Instant::now();
        let json = Json {
            path: "a.json",
            text,
        };
        let root = json.root().expect("valid");
        let list = root.raw("list").expect("list");
        let _ = json.append(&mut Edits::default(), list, &[("a", json!(1))]);
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{:?}",
            started.elapsed()
        );
    }
}

#[test]
fn a_new_item_is_laid_out_like_the_file_around_it() {
    for (text, want) in [
        ("{\"list\":[]}\n", "{\"list\":[{\"a\":1}]}\n"),
        (
            "{\r\n\t\"list\": []\r\n}",
            "{\r\n\t\"list\": [\r\n\t\t{\r\n\t\t\t\"a\": 1\r\n\t\t}\r\n\t]\r\n}",
        ),
        (
            "{\n  \"list\": [\n    { \"b\" : 2 }\n  ]\n}",
            "{\n  \"list\": [\n    { \"b\" : 2 },\n    { \"a\" : 1 }\n  ]\n}",
        ),
    ] {
        let json = Json {
            path: "a.json",
            text,
        };
        let root = json.root().expect("valid");
        let mut edits = Edits::default();
        let list = root.raw("list").expect("list");
        json.append(&mut edits, list, &[("a", json!(1))])
            .expect("append");
        assert_eq!(edits.apply(text).as_deref(), Some(want));
    }
}
