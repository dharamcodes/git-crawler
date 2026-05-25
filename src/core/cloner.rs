use anyhow::{anyhow, Result};
use std::fs;
use std::path::Path;
use std::process::Command;
use tracing::info;

use crate::common::RepoInfo;

// ─────────────────────────────────────────────────────────────
// Git clone
// ─────────────────────────────────────────────────────────────

/// Shallow-clone `clone_url` into `dest_path` using the system `git` binary.
///
/// Performs a `--depth 1 --single-branch` clone to minimise data transfer.
/// Any pre-existing directory at `dest_path` is removed first.
pub fn clone_repository(clone_url: &str, dest_path: &Path) -> Result<()> {
    if dest_path.exists() {
        fs::remove_dir_all(dest_path)?;
    }
    fs::create_dir_all(dest_path)?;

    let output = Command::new("git")
        .args([
            "clone",
            "--depth", "1",
            "--single-branch",
            clone_url,
            dest_path.to_str().unwrap_or(""),
        ])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("git clone failed: {}", stderr));
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────
// Directory size
// ─────────────────────────────────────────────────────────────

/// Recursively compute total size (in bytes) of all files under `path`.
pub fn get_dir_size<P: AsRef<Path>>(path: P) -> Result<u64> {
    let mut total = 0u64;
    if path.as_ref().is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                total += get_dir_size(entry.path())?;
            } else {
                total += meta.len();
            }
        }
    }
    Ok(total)
}

// ─────────────────────────────────────────────────────────────
// File extraction
// ─────────────────────────────────────────────────────────────

/// Recursively scan `repo_dir` and copy qualifying source files into
/// `output_dir/<language>/` subdirectories.
///
/// A file qualifies when:
/// 1. Its extension maps to a supported language in `active_languages`.
/// 2. Its size is ≤ `max_file_size` bytes.
/// 3. The per-repo file count cap (`max_files_per_repo`) has not been reached.
/// 4. It is not empty / whitespace-only.
/// 5. Its path does not look like an AI weight/checkpoint file.
///
/// Returns the number of files successfully extracted.
pub fn extract_repo_files(
    repo_dir: &Path,
    repo: &RepoInfo,
    output_dir: &Path,
    max_file_size: u64,
    max_files_per_repo: usize,
    active_languages: &[String],
) -> Result<(usize, u64)> {
    let mut count = 0usize;
    let mut bytes_extracted = 0u64;
    extract_recursive(
        repo_dir,
        repo_dir,
        repo,
        output_dir,
        max_file_size,
        max_files_per_repo,
        active_languages,
        &mut count,
        &mut bytes_extracted,
    )?;
    Ok((count, bytes_extracted))
}

fn extract_recursive(
    current: &Path,
    repo_dir: &Path,
    repo: &RepoInfo,
    output_dir: &Path,
    max_file_size: u64,
    max_files_per_repo: usize,
    active_languages: &[String],
    count: &mut usize,
    bytes_extracted: &mut u64,
) -> Result<()> {
    if *count >= max_files_per_repo {
        return Ok(());
    }
    if !current.is_dir() {
        return Ok(());
    }

    for entry in fs::read_dir(current)? {
        if *count >= max_files_per_repo {
            break;
        }
        let entry = entry?;
        let path = entry.path();

        // Skip hidden directories / .git
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with('.') {
                continue;
            }
        }

        if path.is_dir() {
            extract_recursive(
                &path,
                repo_dir,
                repo,
                output_dir,
                max_file_size,
                max_files_per_repo,
                active_languages,
                count,
                bytes_extracted,
            )?;
        } else if path.is_file() {
            // Skip AI weight / checkpoint paths
            let path_lower = path.to_string_lossy().to_lowercase();
            if path_lower.contains("weight")
                || path_lower.contains("checkpoint")
                || path_lower.contains("ckpt")
                || path_lower.contains("safetensor")
                || path_lower.contains("gguf")
            {
                continue;
            }

            // Skip binary / model file extensions
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let ext_lc = ext.to_lowercase();
                if matches!(
                    ext_lc.as_str(),
                    "bin" | "safetensors" | "pt" | "pth" | "ckpt"
                        | "gguf" | "onnx" | "tflite" | "pb"
                ) {
                    continue;
                }

                // Only extract files whose language is active
                if let Some(lang) = map_extension_to_language(ext) {
                    if !active_languages.contains(&lang.to_string()) {
                        continue;
                    }

                    // Size check
                    let meta = match fs::metadata(&path) {
                        Ok(m) => m,
                        Err(_) => continue,
                    };
                    if meta.len() > max_file_size || meta.len() == 0 {
                        continue;
                    }

                    // Content check (skip whitespace-only files)
                    let bytes = match fs::read(&path) {
                        Ok(b) => b,
                        Err(_) => continue,
                    };
                    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
                        continue;
                    }

                    // Build destination path: output_dir/<lang>/<repo>_<rel_path>
                    let lang_dir = output_dir.join(lang);
                    if !lang_dir.exists() {
                        let _ = fs::create_dir_all(&lang_dir);
                    }

                    let rel = path.strip_prefix(repo_dir)?;
                    let rel_str = rel.to_string_lossy().replace('/', "_");
                    let safe_repo = repo.full_name.replace('/', "_");
                    let dest_name = format!("{}_{}", safe_repo, rel_str);
                    let dest = lang_dir.join(&dest_name);

                    let overwritten = dest.exists();
                    if fs::write(&dest, &bytes).is_ok() {
                        *count += 1;
                        *bytes_extracted += bytes.len() as u64;
                        if overwritten {
                            info!("[Overwrite] {} → {}", repo.full_name, dest_name);
                        } else {
                            info!("[Save]      {} → {}", repo.full_name, dest_name);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────
// Language mapping
// ─────────────────────────────────────────────────────────────

/// Maps a file extension to its canonical language directory name.
///
/// Returns `None` for extensions that are not tracked.
pub fn map_extension_to_language(ext: &str) -> Option<&'static str> {
    match ext.to_lowercase().as_str() {
        "java"                          => Some("java"),
        "rs"                            => Some("rust"),
        "py" | "pyw"                    => Some("python"),
        "go"                            => Some("go"),
        "cpp" | "cc" | "cxx" | "hpp" | "h" => Some("cpp"),
        "c"                             => Some("c"),
        "cs"                            => Some("csharp"),
        "js" | "jsx" | "mjs" | "cjs"   => Some("javascript"),
        "ts" | "tsx"                    => Some("typescript"),
        "kt" | "kts"                    => Some("kotlin"),
        "swift"                         => Some("swift"),
        "rb"                            => Some("ruby"),
        "php"                           => Some("php"),
        "scala"                         => Some("scala"),
        "sh" | "bash" | "zsh"          => Some("shell"),
        _                               => None,
    }
}

/// Normalises a GitHub-reported language name (e.g. `"C++"`) to the canonical
/// directory name used in `active_languages` (e.g. `"cpp"`).
pub fn normalise_language(name: &str) -> &str {
    let lower = name.to_lowercase();
    match lower.as_str() {
        "java"                  => "java",
        "rust"                  => "rust",
        "python"                => "python",
        "go"                    => "go",
        "c++" | "cpp"           => "cpp",
        "c"                     => "c",
        "c#" | "csharp"         => "csharp",
        "javascript"            => "javascript",
        "typescript"            => "typescript",
        "kotlin"                => "kotlin",
        "swift"                 => "swift",
        "ruby"                  => "ruby",
        "php"                   => "php",
        "scala"                 => "scala",
        "shell" | "bash"        => "shell",
        _                       => name,   // return original (not the temporary lowercase)
    }
}

/// Returns `true` if `lang_name` (as returned by GitHub) matches one of the
/// `active_languages` canonical names.
pub fn is_language_active(lang_name: &str, active_languages: &[String]) -> bool {
    active_languages.contains(&normalise_language(lang_name).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalise_language() {
        assert_eq!(normalise_language("C++"), "cpp");
        assert_eq!(normalise_language("c#"), "csharp");
        assert_eq!(normalise_language("JavaScript"), "javascript");
        assert_eq!(normalise_language("BASH"), "shell");
        assert_eq!(normalise_language("UnknownLang"), "UnknownLang"); // Falls back to original
    }

    #[test]
    fn test_map_extension_to_language() {
        assert_eq!(map_extension_to_language("rs"), Some("rust"));
        assert_eq!(map_extension_to_language("pyw"), Some("python"));
        assert_eq!(map_extension_to_language("kt"), Some("kotlin"));
        assert_eq!(map_extension_to_language("unknown_ext"), None);
    }

    #[test]
    fn test_is_language_active() {
        let active = vec!["rust".to_string(), "cpp".to_string()];
        assert!(is_language_active("Rust", &active));
        assert!(is_language_active("C++", &active));
        assert!(!is_language_active("Java", &active));
    }
}
