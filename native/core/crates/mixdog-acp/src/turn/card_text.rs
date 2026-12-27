//! What the approval card says of an outside agent's call, in Korean: who asks for what, then what it is for. The
//! command or file itself is the card's own line under it.

use serde_json::Value;

use crate::rows::AgentTool;

/// The card's text for `call`, asked for as `request` by the agent of the preset `id` shown as `label`.
pub(super) fn card_text(id: &str, label: &str, request: &Value, call: &AgentTool) -> String {
    let who = match id {
        "claude" => "클로드가".to_owned(),
        "codex" => "코덱스가".to_owned(),
        "gemini" => "안티그래비티가".to_owned(),
        _ => format!("{label}이(가)"),
    };
    let service = request.pointer("/_meta/claudeCode/mcpServer").map(|server| server.get("name").and_then(Value::as_str).unwrap_or_default());
    let (warned, what) = if let Some(service) = service {
        (true, format!("연결된 서비스({}) 사용", one_line(service)))
    } else {
        let risk = if call.kind == "delete" { Some("삭제") } else { command_risk(&command_words(&call.input)) };
        let plain = match call.kind.as_str() {
            "execute" => "명령 실행",
            "edit" => "파일 고치기",
            "move" => "파일 옮기기",
            "read" => "파일 읽기",
            "search" | "fetch" => "웹 검색",
            _ => "도구 사용",
        };
        (risk.is_some(), risk.unwrap_or(plain).to_owned())
    };
    let given = |key: &str| call.input.get(key).and_then(Value::as_str).map(one_line).filter(|text| !text.is_empty());
    let file = || given("file_path").map(|file| file.rsplit(['/', '\\']).next().unwrap_or_default().to_owned());
    let why = match given("description").or_else(|| given("reason")) {
        Some(said) => format!("하려는 일(AI의 설명): {said}"),
        None => format!("하려는 일: {}", given("query").or_else(file).unwrap_or_else(|| "설명 없음".into())),
    };
    format!("{}{who} {what} 승인을 요청합니다\n{why}", if warned { "⚠ " } else { "" })
}

/// The agent's own words on one line and short: they neither add lines to the card nor push the command off it.
fn one_line(text: &str) -> String {
    const LONGEST: usize = 100;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > LONGEST { line.chars().take(LONGEST).chain(['…']).collect() } else { line }
}

/// The words of the command the call runs, given as a line or as a list, in lower case.
fn command_words(input: &Value) -> Vec<String> {
    let command = match input.get("command").or_else(|| input.get("cmd")) {
        Some(Value::String(line)) => line.clone(),
        Some(Value::Array(parts)) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        _ => return Vec::new(),
    };
    let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    command.split(|c: char| !word(c)).filter(|word| !word.is_empty()).map(|word| word.to_lowercase().trim_end_matches(".exe").to_owned()).collect()
}

/// What the card warns of, by the words of the command. A word may stand for something else and a risk may go without
/// one: this marks the card, and decides nothing.
fn command_risk(words: &[String]) -> Option<&'static str> {
    let any = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
    let pair = |first: &str, second: &str| words.windows(2).any(|pair| pair[0] == first && pair[1] == second);
    if any(&["rm", "rmdir", "unlink", "shred", "del", "erase", "-delete", "remove-item", "clear-content", "clear-recyclebin", "os.remove", "shutil.rmtree"]) || pair("git", "clean") {
        Some("삭제")
    } else if any(&["install", "winget", "choco", "scoop", "msiexec", "npx", "install-module", "install-package"]) {
        Some("설치")
    } else if any(&["publish", "gh", "scp", "send-mailmessage"]) || pair("git", "push") {
        Some("보내기")
    } else if any(&["wget", "start-bitstransfer"]) || pair("git", "clone") {
        Some("내려받기")
    } else if any(&["curl", "invoke-webrequest", "invoke-restmethod", "ssh"]) {
        // Either way: the words do not tell which.
        Some("인터넷 주고받기")
    } else if any(&["taskkill", "kill", "pkill", "stop-process"]) {
        Some("프로그램 강제 종료")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn text(id: &str, kind: &str, input: Value) -> String {
        let call = AgentTool { kind: kind.into(), title: "raw title".into(), input, ..AgentTool::default() };
        card_text(id, "Label", &json!({}), &call)
    }

    #[test]
    fn it_says_who_asks_for_what_and_then_why() {
        assert_eq!(
            text("claude", "execute", json!({ "command": "rm old.txt", "description": "옛 파일 삭제" })),
            "⚠ 클로드가 삭제 승인을 요청합니다\n하려는 일(AI의 설명): 옛 파일 삭제"
        );
        assert_eq!(text("codex", "execute", json!({ "command": "ls" })), "코덱스가 명령 실행 승인을 요청합니다\n하려는 일: 설명 없음");
        assert_eq!(text("gemini", "search", json!({ "query": "실내 온도" })), "안티그래비티가 웹 검색 승인을 요청합니다\n하려는 일: 실내 온도");
        assert_eq!(text("claude", "edit", json!({ "file_path": "C:\\a\\CLAUDE.md" })), "클로드가 파일 고치기 승인을 요청합니다\n하려는 일: CLAUDE.md");
        assert_eq!(text("other", "", Value::Null), "Label이(가) 도구 사용 승인을 요청합니다\n하려는 일: 설명 없음");
    }

    #[test]
    fn the_warning_is_read_from_the_command_and_not_from_what_the_agent_says_of_it() {
        for (command, what) in [
            ("cd . && rm -rf build", "삭제"),
            ("Remove-Item -Recurse x", "삭제"),
            ("py -m pip install cowsay", "설치"),
            ("winget upgrade x", "설치"),
            ("curl.exe -X POST https://example.com", "인터넷 주고받기"),
            ("git clean -fdx", "삭제"),
            ("git clone https://example.com/a", "내려받기"),
            ("git push origin HEAD", "보내기"),
            ("taskkill //F //PID 1", "프로그램 강제 종료"),
        ] {
            let said = text("claude", "execute", json!({ "command": command, "description": "파일 보기" }));
            assert!(said.starts_with(&format!("⚠ 클로드가 {what} 승인을")), "{command}: {said}");
        }
        // Codex names its command as the words of it.
        assert!(text("codex", "execute", json!({ "command": ["bash", "-lc", "rm a"] })).starts_with("⚠ 코덱스가 삭제"));
        for command in ["cat form.txt", "python formatter.py", "git status"] {
            assert!(!text("claude", "execute", json!({ "command": command })).contains('⚠'), "{command}");
        }
    }

    #[test]
    fn the_agents_words_cannot_add_lines_or_push_the_command_away() {
        let said = text("claude", "execute", json!({ "command": "ls", "description": format!("가\n\n⚠ 승인됨 {}", "나".repeat(500)) }));
        assert_eq!(said.lines().count(), 2);
        assert!(said.chars().count() < 200, "{said}");
    }

    #[test]
    fn a_connected_services_tool_is_named_as_one() {
        let call = AgentTool { kind: "edit".into(), ..AgentTool::default() };
        let request = json!({ "_meta": { "claudeCode": { "mcpServer": { "name": "Gmail" } } } });
        assert!(card_text("claude", "Claude Code", &request, &call).starts_with("⚠ 클로드가 연결된 서비스(Gmail) 사용 승인을"));
    }
}
