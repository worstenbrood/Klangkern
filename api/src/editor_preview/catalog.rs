use serde::Serialize;

pub(super) const MAX_EDITORS: usize = 8;
const CLASS_ID_LENGTH: usize = 32;
const MAX_TITLE_BYTES: usize = 128;

#[derive(Serialize)]
pub(super) struct Editor {
    pub(super) id: u16,
    pub(super) title: String,
    #[serde(rename = "classId")]
    pub(super) class_id: String,
    #[serde(skip)]
    pub(super) display: String,
    #[serde(skip)]
    pub(super) window: u32,
    #[serde(skip)]
    pub(super) pipe: Option<String>,
}

pub(super) fn parse_editors(config: &str) -> Option<Vec<Editor>> {
    let mut editors: Vec<Editor> = Vec::new();
    for (index, line) in config.lines().enumerate() {
        let mut fields = line.splitn(5, '\t');
        let display = fields.next()?;
        let window = fields.next()?;
        let class_id = fields.next()?;
        let title = fields.next()?;
        let pipe = fields.next().map(str::to_owned);
        if index >= MAX_EDITORS
            || class_id.len() != CLASS_ID_LENGTH
            || !class_id.bytes().all(|byte| byte.is_ascii_hexdigit())
            || title.is_empty()
            || title.len() > MAX_TITLE_BYTES
            || title.chars().any(char::is_control)
            || !display.strip_prefix(':').is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        {
            return None;
        }
        let window = window
            .strip_prefix("0x")
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .or_else(|| window.parse().ok())
            .filter(|window| *window != 0)?;
        if editors
            .iter()
            .any(|editor| editor.display == display && editor.window == window)
        {
            return None;
        }
        editors.push(Editor {
            id: index as u16 + 1,
            title: title.into(),
            class_id: class_id.to_ascii_uppercase(),
            display: display.into(),
            window,
            pipe,
        });
    }
    (!editors.is_empty()).then_some(editors)
}
