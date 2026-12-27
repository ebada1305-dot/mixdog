//! Work the user asked not to be asked about: reading, creating and editing files inside the session's work folder.
//! Anything not plainly that keeps its card.

use std::ffi::OsStr;
use std::path::Component;
use std::path::Path;

use serde_json::Value;

use crate::rows::AgentTool;
use crate::rows::FILE_INPUT_KEYS;

/// Whether the call is the agent's own read or edit of files inside `folder`, asked for as `request`.
pub(crate) fn is_work_folder_call(request: &Value, call: &AgentTool, folder: &Path) -> bool {
    // A connector's tool can call itself a read or an edit: only the agent's own tools count.
    if !matches!(call.kind.as_str(), "read" | "edit") || request.pointer("/_meta/claudeCode/mcpServer").is_some() {
        return false;
    }
    // Every file the call names, wherever it names it: one that is not looked at could be anywhere.
    let files: Vec<&str> = call
        .locations
        .iter()
        .map(|(file, _)| file.as_str())
        .chain(FILE_INPUT_KEYS.iter().chain(&["notebook_path"]).filter_map(|key| call.input.get(*key).and_then(Value::as_str)))
        .collect();
    inside_work_folder(folder, std::env::home_dir().as_deref(), &files)
}

/// Whether every one of `files` is inside the work folder `folder`, none of them a file that steers an agent or a tool.
pub(crate) fn inside_work_folder(folder: &Path, home: Option<&Path>, files: &[&str]) -> bool {
    let Ok(root) = folder.canonicalize() else { return false };
    let own_folder = root.components().any(|part| [".claude", ".codex", ".git"].iter().any(|own| part.as_os_str().eq_ignore_ascii_case(own)));
    let holds_home = home.and_then(|home| home.canonicalize().ok()).is_some_and(|home| home.starts_with(&root));
    if root.parent().is_none() || own_folder || holds_home {
        return false;
    }
    !files.is_empty() && files.iter().all(|file| is_inside(folder, &root, file))
}

/// Whether `file` is a plain file under the work folder, `folder` as the session names it and `root` canonical. Links,
/// junctions, short names and letter case are resolved on the part of the path that exists.
fn is_inside(folder: &Path, root: &Path, file: &str) -> bool {
    // A second colon past a drive's names a stream of another file.
    if file.chars().skip(2).any(|c| c == ':') {
        return false;
    }
    // Asked of the text: joining to a canonical root would resolve `..` away.
    if Path::new(file).components().any(|part| part == Component::ParentDir) {
        return false;
    }
    let path = root.join(file);
    // The name asked for steers an agent as much as the file it leads to.
    let Ok(asked) = path.strip_prefix(folder).or_else(|_| path.strip_prefix(root)) else { return false };
    if !asked.components().map(Component::as_os_str).all(is_plain_name) {
        return false;
    }
    let mut existing = path.as_path();
    let mut missing = Vec::new();
    let real = loop {
        if let Ok(real) = existing.canonicalize() {
            break real;
        }
        // Something is there that leads nowhere: a broken link may point anywhere.
        if existing.symlink_metadata().is_ok() {
            return false;
        }
        let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else { return false };
        missing.push(name);
        existing = parent;
    };
    // A hard link may put a file from outside the folder under a name inside it.
    if real.is_file() && has_other_names(&real) {
        return false;
    }
    let Ok(inside) = real.strip_prefix(root) else { return false };
    // A name that is empty or "." stands for the folder itself, which is no file in it.
    if inside.as_os_str().is_empty() && missing.is_empty() {
        return false;
    }
    inside.components().map(Component::as_os_str).chain(missing).all(is_plain_name)
}

#[cfg(windows)]
fn has_other_names(file: &Path) -> bool {
    std::fs::File::open(file).ok().and_then(|file| mixdog_store::blob_gc::windows_link_count(&file)).is_none_or(|links| links > 1)
}

#[cfg(unix)]
fn has_other_names(file: &Path) -> bool {
    file.metadata().is_ok_and(|meta| std::os::unix::fs::MetadataExt::nlink(&meta) > 1)
}

/// A name that steers no agent and no tool, and that Windows reads as it is written.
fn is_plain_name(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else { return false };
    let lower = name.to_lowercase();
    !(lower.starts_with('.')
        || lower.ends_with(['.', ' '])
        || lower.contains([':', '~'])
        || matches!(lower.as_str(), "claude.md" | "claude.local.md" | "agents.md" | "gemini.md"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::path::PathBuf;

    use super::inside_work_folder;

    /// A fresh `home/work` pair under the temp folder, with one file already in the work folder.
    fn folders(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("mixdog-work-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let work = base.join("home").join("work");
        std::fs::create_dir_all(work.join("sub")).expect("work folder");
        std::fs::write(work.join("sub").join("old.md"), "old").expect("a file");
        (base.join("home"), work)
    }

    fn allows(home: &Path, work: &Path, file: &str) -> bool {
        inside_work_folder(work, Some(home), &[file])
    }

    #[test]
    fn a_file_inside_the_work_folder_new_or_old_is_allowed() {
        let (home, work) = folders("inside");
        for file in ["notes.md", "sub/old.md", "sub/new/deeper.txt", "안내문.md"] {
            assert!(allows(&home, &work, file), "relative {file}");
            assert!(allows(&home, &work, &work.join(file).to_string_lossy()), "absolute {file}");
        }
    }

    #[test]
    fn a_file_outside_the_work_folder_keeps_its_card() {
        let (home, work) = folders("outside");
        for file in ["../secret.txt", "sub/../../secret.txt", "a/../../../secret.txt", "sub/../notes.md"] {
            assert!(!allows(&home, &work, file), "{file}");
        }
        assert!(!allows(&home, &work, &home.join("secret.txt").to_string_lossy()));
        // A sibling whose name only begins like the work folder's.
        assert!(!allows(&home, &work, &home.join("work-other").join("a.txt").to_string_lossy()));
        assert!(!inside_work_folder(&work, Some(&home), &["notes.md", "../secret.txt"]), "one file outside decides");
        assert!(!inside_work_folder(&work, Some(&home), &[]), "a call that names no file");
        assert!(!allows(&home, &work, ""), "an empty name");
        assert!(!allows(&home, &work, "."), "the folder itself");
    }

    #[test]
    fn a_file_that_steers_an_agent_or_a_tool_keeps_its_card() {
        let (home, work) = folders("steering");
        for file in [
            "CLAUDE.md", "claude.md", "sub/AGENTS.md", "GEMINI.md", "CLAUDE.local.md", ".claude/settings.json", ".codex/config.toml",
            ".mcp.json", ".git/config", ".env", "sub/.vscode/tasks.json", "CLAUDE.md.", "CLAUDE.md ", "CLAUDE.md::$DATA",
            "notes.md:hidden", "안내문.md:hidden", "CLAUDE~1/settings.json",
        ] {
            assert!(!allows(&home, &work, file), "{file}");
        }
    }

    #[test]
    fn the_home_folder_a_drive_root_and_an_agents_own_folder_are_no_work_folder() {
        let (home, work) = folders("roots");
        assert!(!inside_work_folder(&home, Some(&home), &["notes.md"]), "home");
        assert!(!inside_work_folder(home.parent().expect("base"), Some(&home), &["notes.md"]), "above home");
        let drive = work.ancestors().last().expect("root").to_path_buf();
        assert!(!inside_work_folder(&drive, Some(&home), &["notes.md"]), "drive root");
        let claude = home.join(".claude");
        std::fs::create_dir_all(&claude).expect("folder");
        assert!(!inside_work_folder(&claude, Some(&home), &["notes.md"]), "an agent's own folder");
        assert!(!inside_work_folder(&work.join("missing"), Some(&home), &["notes.md"]), "a folder that is not there");
    }

    #[test]
    fn a_file_with_a_second_name_elsewhere_keeps_its_card() {
        let (home, work) = folders("linked");
        let outside = home.join("secret.txt");
        std::fs::write(&outside, "secret").expect("a file");
        std::fs::hard_link(&outside, work.join("linked.txt")).expect("a hard link");
        assert!(!allows(&home, &work, "linked.txt"));
    }

    #[cfg(windows)]
    fn junction(door: &Path, to: &Path) {
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(door).arg(to).output().expect("mklink");
        assert!(made.status.success(), "{made:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_out_of_the_work_folder_keeps_its_card() {
        let (home, work) = folders("junction");
        let outside = home.join("outside");
        std::fs::create_dir_all(&outside).expect("folder");
        junction(&work.join("door"), &outside);
        assert!(!allows(&home, &work, "door/new.txt"));
    }

    #[cfg(windows)]
    #[test]
    fn a_steering_name_that_leads_to_a_plain_folder_keeps_its_card() {
        let (home, work) = folders("named");
        junction(&work.join(".claude"), &work.join("sub"));
        assert!(!allows(&home, &work, ".claude/old.md"));
        assert!(!allows(&home, &work, &work.join(".claude").join("old.md").to_string_lossy()));
    }
}
