use std::path::Path;

use ignore::WalkBuilder;

#[derive(Debug, Clone, Default)]
pub struct IgnoreMatcher {
    patterns: Vec<String>,
}

impl IgnoreMatcher {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn load(root: &Path) -> Self {
        if root.is_file() {
            return Self::empty();
        }
        let mut patterns = vec![
            ".git/**".into(),
            ".photonix/**".into(),
            "target/**".into(),
            "node_modules/**".into(),
            ".turbo/**".into(),
            ".next/**".into(),
            "dist/**".into(),
            "build/**".into(),
            ".venv/**".into(),
            "__pycache__/**".into(),
        ];
        let ignore_path = root.join(".photonixignore");
        if ignore_path.exists() {
            if let Ok(text) = std::fs::read_to_string(ignore_path) {
                for line in text.lines() {
                    let line = line.trim();
                    if !line.is_empty() && !line.starts_with('#') {
                        patterns.push(line.to_string());
                    }
                }
            }
        }
        Self { patterns }
    }

    pub fn should_skip(&self, relative: &str) -> bool {
        for pat in &self.patterns {
            if glob_match(pat, relative) {
                return true;
            }
        }
        false
    }
}

fn glob_match(pat: &str, path: &str) -> bool {
    let pat = pat.trim_end_matches("/**").trim_start_matches("**/");
    let pat_clean = pat.trim_end_matches("/*").trim_end_matches('*');

    #[cfg(windows)]
    let (pat_norm, path_norm) = (
        pat_clean.to_ascii_lowercase().replace('\\', "/"),
        path.to_ascii_lowercase().replace('\\', "/"),
    );
    #[cfg(not(windows))]
    let (pat_norm, path_norm) = (
        pat_clean.replace('\\', "/"),
        path.replace('\\', "/"),
    );

    if path_norm.starts_with(&pat_norm) || path_norm == pat_norm {
        return true;
    }
    for segment in path_norm.split('/') {
        if segment == pat_norm {
            return true;
        }
    }
    false
}

pub fn walk_workspace(root: &Path, ignore: &IgnoreMatcher) -> Vec<std::path::PathBuf> {
    walk_workspace_roots(&[root], ignore)
}

pub fn walk_workspace_roots(roots: &[&Path], ignore: &IgnoreMatcher) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for root in roots {
        let mut builder = WalkBuilder::new(root);
        builder.hidden(false).git_ignore(true);
        builder.filter_entry(|entry| {
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = entry.file_name().to_string_lossy();
                if name.eq_ignore_ascii_case(".git")
                    || name.eq_ignore_ascii_case("node_modules")
                    || name.eq_ignore_ascii_case("target")
                    || name.eq_ignore_ascii_case(".photonix")
                    || name.eq_ignore_ascii_case(".turbo")
                    || name.eq_ignore_ascii_case(".next")
                    || name.eq_ignore_ascii_case(".venv")
                    || name.eq_ignore_ascii_case("__pycache__")
                {
                    return false;
                }
            }
            true
        });
        for entry in builder.build() {
            let Ok(entry) = entry else { continue };
            if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
                let rel_str = rel.to_string_lossy();
                if !ignore.should_skip(&rel_str) {
                    out.push(entry.path().to_path_buf());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_nested_node_modules_and_target() {
        let ignore = IgnoreMatcher::load(Path::new("."));
        assert!(ignore.should_skip("frontend/node_modules/package.json"));
        assert!(ignore.should_skip("server/target/debug/app.exe"));
        assert!(ignore.should_skip("sub/.git/config"));
        assert!(!ignore.should_skip("src/main.rs"));
        assert!(!ignore.should_skip("frontend/src/app.tsx"));
    }
}
