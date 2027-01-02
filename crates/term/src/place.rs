use crate::profile::{Kind, Profile};

const LIMIT: usize = 8192;

#[derive(Default)]
pub struct Reported {
    carry: Vec<u8>,
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|part| part == needle)
}

fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn place(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    if let Some(path) = text.strip_prefix("9;9;") {
        let path = path.trim().trim_matches('"');
        return (!path.is_empty()).then(|| path.to_owned());
    }
    let url = text.strip_prefix("7;")?.strip_prefix("file://")?;
    let path = decoded(&url[url.find('/')?..]);
    let drive = path.as_bytes();
    let windows = drive.len() > 2 && drive[1].is_ascii_alphabetic() && drive[2] == b':';
    Some(if windows { path[1..].to_owned() } else { path })
}

impl Reported {
    pub fn feed(&mut self, bytes: &[u8]) -> Option<String> {
        self.carry.extend_from_slice(bytes);
        let mut found = None;
        let mut from = 0;
        loop {
            let Some(start) = find(&self.carry[from..], b"\x1b]").map(|at| at + from) else {
                let keep = usize::from(self.carry.last() == Some(&0x1b));
                self.carry.drain(..self.carry.len() - keep);
                return found;
            };
            let body = start + 2;
            let rest = &self.carry[body..];
            let bell = rest.iter().position(|b| *b == 7).map(|at| (at, 1));
            let st = find(rest, b"\x1b\\").map(|at| (at, 2));
            let end = match (bell, st) {
                (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
                (a, b) => a.or(b),
            };
            let Some((len, mark)) = end else {
                let drop = if rest.len() > LIMIT {
                    self.carry.len()
                } else {
                    start
                };
                self.carry.drain(..drop);
                return found;
            };
            if let Some(path) = place(&rest[..len]) {
                found = Some(path);
            }
            from = body + len + mark;
        }
    }
}

const POWERSHELL: &str = "$global:MalaktPrompt = $function:prompt; function global:prompt { $l = $executionContext.SessionState.Path.CurrentLocation; if ($l.Provider.Name -eq 'FileSystem') { [Environment]::CurrentDirectory = $l.ProviderPath; [Console]::Write([string][char]27 + ']9;9;' + $l.ProviderPath + [string][char]7) }; & $global:MalaktPrompt }";
const CMD_REPORT: &str = "$E]9;9;$P$E\\";
const CMD_PROMPT: &str = "$P$G";
const BASH: &str = "printf '\\033]7;file://%s%s\\033\\\\' \"$HOSTNAME\" \"${PWD//\\%/%25}\"";

fn program_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

pub fn prompt_args(profile: &Profile) -> Vec<String> {
    match program_name(&profile.program).as_str() {
        "pwsh" | "powershell" => ["-NoExit", "-Command", POWERSHELL].map(String::from).into(),
        _ => Vec::new(),
    }
}

pub fn prompt_env(
    profile: &Profile,
    have: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    if profile.kind == Kind::Wsl {
        return vec![("PROMPT_COMMAND".to_owned(), BASH.to_owned())];
    }
    if program_name(&profile.program) != "cmd" {
        return Vec::new();
    }
    let own = have("PROMPT")
        .filter(|own| !own.is_empty())
        .unwrap_or_else(|| CMD_PROMPT.to_owned());
    if own.contains("]9;9;") {
        return Vec::new();
    }
    vec![("PROMPT".to_owned(), format!("{CMD_REPORT}{own}"))]
}

#[cfg(test)]
mod tests {
    use super::{prompt_args, prompt_env, Reported};
    use crate::profile::windows_profiles;

    #[test]
    fn the_folder_a_prompt_reports_is_read_across_chunks() {
        let mut seen = Reported::default();
        assert_eq!(
            seen.feed(b"q7xk\x1b]9;9;C:\\q7xk2mvp\x1b\\> "),
            Some("C:\\q7xk2mvp".into())
        );
        assert_eq!(seen.feed(b"h3nd\x1b]9;9;\"C:\\w8rn"), None);
        assert_eq!(seen.feed(b" p5ke\"\x07"), Some("C:\\w8rn p5ke".into()));
        assert_eq!(seen.feed(b"\x1b"), None);
        assert_eq!(
            seen.feed(b"]7;file://q7xk2mvp/home/h3nd%20wzr\x1b\\$ "),
            Some("/home/h3nd wzr".into())
        );
        assert_eq!(
            seen.feed(b"\x1b]7;file://q7xk2mvp/C:/w8rn\x07"),
            Some("C:/w8rn".into())
        );
        assert_eq!(seen.feed(b"\x1b]0;q7xk2mvp\x07plain"), None);
        assert_eq!(
            seen.feed(b"\x1b]9;9;/a\x07\x1b]9;9;/b\x07"),
            Some("/b".into())
        );
    }

    #[test]
    fn each_windows_shell_is_started_with_a_prompt_that_reports_its_folder() {
        let profiles = windows_profiles(&["q7xk2mvp".to_owned()], |_| true);
        let none = |_: &str| None;
        let of = |id: &str| profiles.iter().find(|p| p.id == id).unwrap();
        for id in ["pwsh", "powershell"] {
            let args = prompt_args(of(id));
            assert_eq!(&args[..2], ["-NoExit", "-Command"]);
            assert!(args[2].contains("]9;9;") && !args[2].contains('"'));
            assert!(prompt_env(of(id), none).is_empty());
        }
        assert!(prompt_args(of("cmd")).is_empty());
        assert_eq!(
            prompt_env(of("cmd"), none),
            [("PROMPT".to_owned(), "$E]9;9;$P$E\\$P$G".to_owned())]
        );
        assert_eq!(
            prompt_env(of("cmd"), |_| Some("$G".to_owned())),
            [("PROMPT".to_owned(), "$E]9;9;$P$E\\$G".to_owned())]
        );
        assert!(prompt_env(of("cmd"), |_| Some("$E]9;9;$P$E\\$G".to_owned())).is_empty());
        let wsl = prompt_env(of("wsl:q7xk2mvp"), none);
        assert_eq!(wsl.len(), 1);
        assert_eq!(wsl[0].0, "PROMPT_COMMAND");
        assert!(wsl[0].1.contains("]7;file://"));
    }
}
