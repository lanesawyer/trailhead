//! Holds a guide's code to the files it shows. A fenced block in a guide is marked with the line
//! `<!-- shown: <path>#<region> -->` just before it: the block must read as the file at `<path>` (from the guide's own
//! directory) does between `// region: <region>` and `// endregion: <region>`, or the whole file without `#<region>`.
//! A region may come in several pieces, which the block shows in order, a blank line apart; each is taken without its
//! marker lines, nor those of any region inside it, and with its common indentation removed. Every `rust` block in a guide must be marked, so none is left that nothing compiles.

use std::fs;
use std::path::Path;

/// Each block of the guide at `guide` that differs from what it shows, or shows nothing, in words.
pub fn check(guide: &Path) -> Vec<String> {
    let dir = guide.parent().expect("a guide is in a directory");
    let text = fs::read_to_string(guide).unwrap_or_else(|e| panic!("{}: {e}", guide.display()));
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    let mut shown: Option<(usize, &str)> = None;
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim();
        if let Some(target) = line.strip_prefix("<!-- shown:").and_then(|t| t.strip_suffix("-->")) {
            shown = Some((at + 1, target.trim()));
            at += 1;
            continue;
        }
        let Some(language) = line.strip_prefix("```") else {
            if !line.is_empty() {
                shown = None;
            }
            at += 1;
            continue;
        };
        let indent = lines[at].len() - lines[at].trim_start().len();
        let start = at + 1;
        let mut end = start;
        while end < lines.len() && lines[end].trim() != "```" {
            end += 1;
        }
        let block: Vec<&str> =
            lines[start..end].iter().map(|l| l.get(indent..).unwrap_or(l.trim_start()).trim_end()).collect();
        match shown.take() {
            Some((marked, target)) => {
                if let Err(why) = compare(dir, target, &block) {
                    found.push(format!("{}:{marked}: {target}: {why}", guide.display()));
                }
            }
            None if language == "rust" => {
                found.push(format!("{}:{}: a rust block that shows no file", guide.display(), at + 1));
            }
            None => {}
        }
        at = end + 1;
    }
    found
}

/// Whether `block` reads as what `target` (`path#region`, or `path`) names.
fn compare(dir: &Path, target: &str, block: &[&str]) -> Result<(), String> {
    let (path, region) = match target.split_once('#') {
        Some((path, region)) => (path, Some(region)),
        None => (target, None),
    };
    let source = fs::read_to_string(dir.join(path)).map_err(|e| format!("can't read it: {e}"))?;
    let wanted = match region {
        Some(region) => region_of(&source, region)?,
        None => source.lines().filter(|l| !is_marker(l)).map(str::to_string).collect(),
    };
    let wanted = dedent(&wanted);
    if wanted.len() == block.len() && wanted.iter().zip(block).all(|(w, b)| w == b) {
        return Ok(());
    }
    let line = wanted.iter().zip(block).position(|(w, b)| w != b).unwrap_or(wanted.len().min(block.len()));
    Err(format!(
        "the block differs from the file at its line {}:\n  file:  {}\n  guide: {}\nthe file's text:\n{}",
        line + 1,
        wanted.get(line).map_or("(the end)", String::as_str),
        block.get(line).copied().unwrap_or("(the end)"),
        wanted.join("\n"),
    ))
}

/// The lines between each `// region: <name>` and the `// endregion: <name>` after it, the pieces a blank line apart,
/// each without its markers and its own indentation.
fn region_of(source: &str, name: &str) -> Result<Vec<String>, String> {
    let lines: Vec<&str> = source.lines().collect();
    let open = format!("// region: {name}");
    let close = format!("// endregion: {name}");
    let mut pieces: Vec<Vec<String>> = Vec::new();
    let mut at = 0;
    while let Some(start) = lines[at..].iter().position(|l| l.trim() == open).map(|s| s + at) {
        let end =
            lines[start..].iter().position(|l| l.trim() == close).ok_or(format!("no `{close}` after `{open}`"))?;
        let piece: Vec<String> = lines[start + 1..start + end].iter().map(|l| l.to_string()).collect();
        pieces.push(dedent(&piece).into_iter().filter(|l| !is_marker(l)).collect());
        at = start + end + 1;
    }
    if pieces.is_empty() {
        return Err(format!("no `{open}` in it"));
    }
    Ok(pieces.join(&String::new()))
}

fn is_marker(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("// region: ") || line.starts_with("// endregion: ")
}

/// `lines` with the indentation they all share taken off.
fn dedent(lines: &[String]) -> Vec<String> {
    let shared = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min();
    lines.iter().map(|l| l.get(shared.unwrap_or(0)..).unwrap_or("").trim_end().to_string()).collect()
}
