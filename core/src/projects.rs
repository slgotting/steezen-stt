use std::collections::VecDeque;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 4;
const MAX_DIRS: usize = 20_000;
const DOC_CHARS: usize = 3_000;
const DOCS: &[&str] = &["README.md", "CLAUDE.md", "PROJECT-SPEC.md", "PROJECT-SPEC.txt", "README.txt", "README"];
const SKIP: &[&str] = &["node_modules", "target", "build", "dist", "venv", "__pycache__", "Library", "Temp", "obj"];

pub struct ProjectDocs {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub text: String,
}

fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub fn expand(dir: &str) -> PathBuf {
    match dir.trim().strip_prefix('~') {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(dir.trim()),
    }
}

pub fn roots(list: &str) -> Vec<PathBuf> {
    list.split([',', '\n']).filter(|d| !d.trim().is_empty()).map(expand).collect()
}

fn find_dir(word: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    let target = normalize(word);
    if target.is_empty() {
        return None;
    }
    let mut queue: VecDeque<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut seen = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        seen += 1;
        if seen > MAX_DIRS {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut children: Vec<PathBuf> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
        children.sort();
        for child in children {
            let name = child.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                continue;
            }
            if normalize(&name) == target {
                return Some(child);
            }
            if depth + 1 < MAX_DEPTH {
                queue.push_back((child, depth + 1));
            }
        }
    }
    None
}

fn excerpt(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(DOC_CHARS).collect())
}

pub fn lookup(word: &str, list: &str) -> Option<ProjectDocs> {
    let dir = find_dir(word, &roots(list))?;
    let found: Vec<(PathBuf, String)> = DOCS.iter().map(|d| dir.join(d)).filter_map(|p| excerpt(&p).map(|t| (p, t))).take(2).collect();
    let text = found.iter().map(|(p, t)| format!("--- {} ---\n{t}", p.file_name().unwrap_or_default().to_string_lossy())).collect::<Vec<_>>().join("\n\n");
    let text = if text.is_empty() { format!("A project folder named {} exists at {}, with no README.", dir.file_name().unwrap_or_default().to_string_lossy(), dir.display()) } else { text };
    Some(ProjectDocs { dir, files: found.into_iter().map(|(p, _)| p).collect(), text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_project_by_name_ignoring_case_and_separators() {
        let root = std::env::temp_dir().join(format!("steezen-projects-{}", std::process::id()));
        let project = root.join("content-creation").join("auto-kiln");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(root.join("node_modules").join("autokiln")).unwrap();
        std::fs::write(project.join("README.md"), "# Autokiln\nA video studio.").unwrap();
        let docs = lookup("AutoKiln", &root.to_string_lossy()).unwrap();
        assert_eq!(docs.dir, project);
        assert!(docs.text.contains("A video studio."));
        assert!(lookup("missing", &root.to_string_lossy()).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
