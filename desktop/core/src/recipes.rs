//! Recipes: what to make from a transcript. Every recipe fills the same JSON
//! shape; a recipe's prompt says which parts matter and how many items to
//! write, and leaves the rest as empty lists.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    #[serde(skip)]
    pub instructions: &'static str,
}

pub const RECIPES: &[Recipe] = &[
    Recipe {
        id: "lecture",
        name: "Lecture / study",
        description: "One main speaker teaching a topic. Notes by topic, key terms, practice questions and flashcards.",
        instructions: "This is a lecture, class or talk that the listener wants to learn from.
- sections: structured study notes in the order the topics came up. 3 to 8 sections, each with 3 to 8 points. Points are full, self-contained sentences that explain, not just name, the idea. Include formulas, definitions, examples and anything the speaker said will be on a test.
- key_terms: every important term with a one or two sentence definition as used in this lecture.
- questions: 6 to 12 practice questions that test understanding, not trivia. Mix kinds: about a third mcq (exactly 4 choices, one correct, answer = the correct choice text), a third short (answer in one or two sentences), a third explain (answer = a model answer of 3 to 5 sentences).
- flashcards: 8 to 20 cards, front = a term or a question, back = a short answer.
- todos: only real tasks the speaker set (readings, assignments, deadlines). due = the date if one was given.
- decisions: empty.",
    },
    Recipe {
        id: "meeting",
        name: "Meeting",
        description: "Several people discussing and deciding. Summary, decisions and todos with owners and dates.",
        instructions: "This is a meeting or group discussion.
- sections: the main topics discussed, each with the key points, positions and numbers mentioned. 2 to 6 sections.
- decisions: every decision that was made, one sentence each.
- todos: every action item, with owner (the person's name as said, or \"me\" if the speaker took it on) and due date when one was given or clearly implied.
- key_terms: only project names or jargon a newcomer would not know; usually empty.
- questions and flashcards: empty.",
    },
    Recipe {
        id: "braindump",
        name: "Brain dump",
        description: "You talking to yourself. Cleaned-up ideas, todos and reminders.",
        instructions: "This is one person thinking out loud: ideas, plans, reminders, journaling.
- sections: group the ideas into clear themes and rewrite each idea as a clean, complete sentence in the speaker's voice. Keep every distinct idea; drop filler and repetition.
- todos: everything the speaker said they need or want to do, including vague ones (\"should call mum\").
- decisions: anything the speaker decided.
- key_terms, questions and flashcards: empty.",
    },
    Recipe {
        id: "call",
        name: "Call / conversation",
        description: "Two people talking. Summary, what each person said, follow-ups.",
        instructions: "This is a conversation or call between two or a few people.
- sections: the topics covered, with what each person said or wanted. 2 to 5 sections.
- todos: follow-ups and promises made, with owner where clear.
- decisions: agreements reached.
- key_terms, questions and flashcards: empty.",
    },
];

pub fn get(id: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.id == id)
}

fn timed(extra: Value) -> Value {
    let mut props = json!({
        "at": { "type": "string", "description": "Transcript timestamp this came from, as written in the transcript (e.g. 12:05), or empty" }
    });
    props.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let mut required: Vec<String> = props.as_object().unwrap().keys().cloned().collect();
    required.sort();
    json!({ "type": "object", "additionalProperties": false, "properties": props, "required": required })
}

fn array(items: Value) -> Value {
    json!({ "type": "array", "items": items })
}

/// How a note point is coloured in the editor.
pub const POINT_KINDS: [&str; 6] = ["point", "definition", "example", "formula", "important", "exam"];

/// The JSON Schema every recipe must return.
pub fn notes_schema() -> Value {
    let s = json!({ "type": "string" });
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "title": { "type": "string", "description": "Specific title, at most 8 words, no date" },
            "summary": { "type": "string", "description": "2 to 4 sentences: what this recording is and its main outcome" },
            "tags": array(json!({ "type": "string", "description": "lowercase topic tag" })),
            "sections": array(json!({
                "type": "object", "additionalProperties": false,
                "properties": { "heading": s, "points": array(timed(json!({
                    "text": { "type": "string", "description": "May use **term** and ==key phrase== markup, see the instructions" },
                    "kind": { "type": "string", "enum": POINT_KINDS }
                }))) },
                "required": ["heading", "points"]
            })),
            "key_terms": array(json!({
                "type": "object", "additionalProperties": false,
                "properties": { "term": s, "definition": s }, "required": ["definition", "term"]
            })),
            "decisions": array(timed(json!({ "text": s }))),
            "todos": array(timed(json!({
                "text": s,
                "due": { "type": "string", "description": "YYYY-MM-DD or empty" },
                "owner": { "type": "string", "description": "who does it, or empty" }
            }))),
            "questions": array(timed(json!({
                "kind": { "type": "string", "enum": ["mcq", "short", "explain"] },
                "prompt": s,
                "choices": array(s.clone()),
                "answer": s
            }))),
            "flashcards": array(timed(json!({ "front": s, "back": s })))
        },
        "required": ["title", "summary", "tags", "sections", "key_terms", "decisions", "todos", "questions", "flashcards"]
    })
}

pub fn classify_schema() -> Value {
    let ids: Vec<&str> = RECIPES.iter().map(|r| r.id).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "recipe": { "type": "string", "enum": ids },
            "language": { "type": "string", "description": "ISO 639-1 code of the spoken language" }
        },
        "required": ["language", "recipe"]
    })
}

/// Asks which of the user's subjects a recording belongs to. "none" when
/// nothing fits; the user confirms whatever comes back.
pub fn category_schema(names: &[String]) -> Value {
    let mut options: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
    options.push("none");
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": { "subject": { "type": "string", "enum": options } },
        "required": ["subject"]
    })
}

pub fn category_system(names: &[String]) -> String {
    let mut s = String::from(
        "You file a student's notes into their subjects. Pick the one subject the notes below belong to, \
or \"none\" if none of them clearly fits. Only use a subject from this list:\n",
    );
    for n in names {
        s.push_str(&format!("- {n}\n"));
    }
    s
}

pub fn classify_system() -> String {
    let mut s = String::from(
        "You sort voice recordings. Read the start of the transcript and pick the recipe that fits best.\nRecipes:\n",
    );
    for r in RECIPES {
        s.push_str(&format!("- {}: {}\n", r.id, r.description));
    }
    s
}

pub fn notes_system(recipe: &Recipe, today: &str, recorded: &str, extra: &str) -> String {
    let mut s = format!(
        "You turn transcripts from a pocket voice recorder into notes in a personal knowledge app.
Today is {today}. The recording was made {recorded}. Resolve relative dates (\"next Friday\") against the recording date.
The transcript comes from speech recognition and has errors: fix obvious mis-hearings from context, never invent content that was not said.
Each transcript line starts with its timestamp in square brackets. Set \"at\" on every item to the timestamp of the line it mainly comes from, written exactly as in the transcript (without brackets).
Write in the language of the transcript. Be specific: names, numbers, examples. No filler such as \"the speaker discussed\".
Make the notes easy to scan, because the app colour-codes them:
- Set \"kind\" on every section point: \"definition\" (what something is), \"example\" (a worked example or illustration), \"formula\" (an equation, rule or procedure), \"important\" (a key idea the rest depends on), \"exam\" (the speaker said it will be assessed, or stressed remembering it), otherwise \"point\". Use \"important\" and \"exam\" sparingly so they stand out.
- In point text, wrap technical terms the first time they appear in a section in **double asterisks**.
- Wrap the single most important phrase of a point in ==double equals== (a few words, at most one per point, and not on every point).
- Use no other markup.
Return only the JSON object.

Recipe: {}
{}
",
        recipe.name, recipe.instructions
    );
    if !extra.trim().is_empty() {
        s.push_str("\nExtra instructions from the user:\n");
        s.push_str(extra.trim());
        s.push('\n');
    }
    s
}

// ---------------------------------------------------------------- parsed output

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Notes {
    pub title: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub sections: Vec<Section>,
    pub key_terms: Vec<KeyTerm>,
    pub decisions: Vec<Timed>,
    pub todos: Vec<Todo>,
    pub questions: Vec<QuestionOut>,
    pub flashcards: Vec<Flashcard>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Section {
    pub heading: String,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Point {
    pub text: String,
    pub at: String,
    /// One of POINT_KINDS; empty in notes made before colour coding.
    pub kind: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Timed {
    pub text: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct KeyTerm {
    pub term: String,
    pub definition: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Todo {
    pub text: String,
    pub due: String,
    pub owner: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct QuestionOut {
    pub kind: String,
    pub prompt: String,
    pub choices: Vec<String>,
    pub answer: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Flashcard {
    pub front: String,
    pub back: String,
    pub at: String,
}

/// "12:05" or "1:02:03" to milliseconds.
pub fn parse_at(s: &str) -> Option<i64> {
    let s = s.trim().trim_matches(|c| c == '[' || c == ']');
    if s.is_empty() {
        return None;
    }
    let mut total = 0i64;
    for part in s.split(':') {
        let v: f64 = part.trim().parse().ok()?;
        total = total * 60 + v as i64;
    }
    Some(total * 1000)
}

pub fn format_at(ms: i64, long: bool) -> String {
    let s = ms / 1000;
    if long {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Transcript as the model sees it: one "[mm:ss] text" line per segment.
pub fn transcript_text(segments: &[(i64, String)]) -> String {
    let long = segments.last().is_some_and(|(s, _)| *s >= 3_600_000);
    let mut out = String::new();
    for (start, text) in segments {
        out.push_str(&format!("[{}] {}\n", format_at(*start, long), text));
    }
    out
}

/// Tolerant date check for todos: keep only YYYY-MM-DD.
pub fn clean_due(s: &str) -> Option<String> {
    let s = s.trim();
    let ok = s.len() == 10
        && s.chars().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() });
    ok.then(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps() {
        assert_eq!(parse_at("12:05"), Some(725_000));
        assert_eq!(parse_at("[1:02:03]"), Some(3_723_000));
        assert_eq!(parse_at(""), None);
        assert_eq!(format_at(725_000, false), "12:05");
        assert_eq!(format_at(3_723_000, true), "1:02:03");
        assert_eq!(clean_due("2026-12-04"), Some("2026-12-04".into()));
        assert_eq!(clean_due("Friday"), None);
    }

    #[test]
    fn schema_is_strict() {
        let s = notes_schema();
        let todo = &s["properties"]["todos"]["items"];
        assert_eq!(todo["additionalProperties"], false);
        assert_eq!(todo["required"].as_array().unwrap().len(), 4);
        let n: Notes = serde_json::from_value(json!({"title": "x", "todos": [{"text": "a"}]})).unwrap();
        assert_eq!(n.todos[0].text, "a");
    }
}
