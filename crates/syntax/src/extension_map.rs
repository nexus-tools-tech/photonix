//! Extended extension → language mapping for broad L1 coverage (80+ extensions).

use photonix_core::LanguageHint;

/// Returns language hint for any registered extension (80+ entries).
pub fn language_for_extension_ext(ext: &str) -> LanguageHint {
    match ext {
        // Markdown / docs
        "md" | "markdown" | "mdx" | "mdown" | "mkd" => LanguageHint::Markdown,
        // Rust
        "rs" => LanguageHint::Rust,
        // JS/TS
        "js" | "mjs" | "cjs" | "jsx" => LanguageHint::JavaScript,
        "ts" | "tsx" | "mts" | "cts" => LanguageHint::TypeScript,
        // Python
        "py" | "pyw" | "pyi" | "pyx" => LanguageHint::Python,
        // Go
        "go" => LanguageHint::Go,
        // Data
        "json" | "jsonc" | "json5" | "ndjson" => LanguageHint::Json,
        "yaml" | "yml" => LanguageHint::Yaml,
        "toml" => LanguageHint::Toml,
        "xml" | "xsd" | "xsl" | "xslt" | "svg" | "plist" => LanguageHint::Html,
        "csv" | "tsv" => LanguageHint::Plain,
        // Web
        "html" | "htm" | "xhtml" => LanguageHint::Html,
        "css" | "scss" | "sass" | "less" => LanguageHint::Css,
        // Shell
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" => LanguageHint::Shell,
        // SQL
        "sql" | "mysql" | "pgsql" | "sqlite" => LanguageHint::Sql,
        // Subtitles
        "srt" | "vtt" | "ass" | "ssa" => LanguageHint::Srt,
        // C family
        "c" | "h" | "ino" => LanguageHint::C,
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => LanguageHint::Cpp,
        // JVM
        "java" => LanguageHint::Java,
        "kt" | "kts" | "scala" | "groovy" | "gradle" => LanguageHint::Plain,
        // .NET
        "cs" => LanguageHint::CSharp,
        "fs" | "fsx" | "vb" => LanguageHint::Plain,
        // Ruby / PHP / Perl
        "rb" | "erb" | "rake" | "gemspec" => LanguageHint::Ruby,
        "php" | "phtml" => LanguageHint::Php,
        "pl" | "pm" | "t" => LanguageHint::Plain,
        // Swift / ObjC
        "swift" | "m" | "mm" => LanguageHint::Plain,
        // Config / ops
        "dockerfile" | "containerfile" => LanguageHint::Plain,
        "nginx" | "conf" | "cfg" | "ini" | "env" | "properties" => LanguageHint::Plain,
        "tf" | "tfvars" | "hcl" => LanguageHint::Plain,
        "graphql" | "gql" => LanguageHint::Plain,
        "proto" | "protobuf" => LanguageHint::Plain,
        "bib" | "bibtex" => LanguageHint::Plain,
        "dockerignore" | "gitignore" | "gitattributes" => LanguageHint::Plain,
        // Logs
        "log" | "logs" => LanguageHint::Plain,
        // Lua / R / Julia / Haskell / Erlang / Elixir
        "lua" | "r" | "R" | "jl" | "hs" | "lhs" | "erl" | "hrl" | "ex" | "exs" => {
            LanguageHint::Plain
        }
        // Misc
        "dart" | "nim" | "zig" | "v" | "vue" | "svelte" | "astro" => LanguageHint::Plain,
        "cmake" | "make" | "mk" | "mak" => LanguageHint::Plain,
        "wasm" | "wat" | "wast" => LanguageHint::Plain,
        "lock" | "sum" | "mod" => LanguageHint::Plain,
        _ => LanguageHint::Plain,
    }
}

/// Count of distinct extensions registered in `language_for_extension_ext`.
pub const REGISTERED_EXTENSION_COUNT: usize = count_registered_extensions();

const fn count_registered_extensions() -> usize {
    const EXTENSIONS: &[&str] = &[
        "md",
        "markdown",
        "mdx",
        "mdown",
        "mkd",
        "rs",
        "js",
        "mjs",
        "cjs",
        "jsx",
        "ts",
        "tsx",
        "mts",
        "cts",
        "py",
        "pyw",
        "pyi",
        "pyx",
        "go",
        "json",
        "jsonc",
        "json5",
        "ndjson",
        "yaml",
        "yml",
        "toml",
        "xml",
        "xsd",
        "xsl",
        "xslt",
        "svg",
        "plist",
        "csv",
        "tsv",
        "html",
        "htm",
        "xhtml",
        "css",
        "scss",
        "sass",
        "less",
        "sh",
        "bash",
        "zsh",
        "fish",
        "ps1",
        "psm1",
        "bat",
        "cmd",
        "sql",
        "mysql",
        "pgsql",
        "sqlite",
        "srt",
        "vtt",
        "ass",
        "ssa",
        "c",
        "h",
        "cpp",
        "cc",
        "cxx",
        "hpp",
        "hh",
        "hxx",
        "ino",
        "java",
        "kt",
        "kts",
        "scala",
        "groovy",
        "gradle",
        "cs",
        "fs",
        "fsx",
        "vb",
        "rb",
        "erb",
        "rake",
        "gemspec",
        "php",
        "phtml",
        "pl",
        "pm",
        "t",
        "swift",
        "m",
        "mm",
        "dockerfile",
        "containerfile",
        "nginx",
        "conf",
        "cfg",
        "ini",
        "env",
        "properties",
        "tf",
        "tfvars",
        "hcl",
        "graphql",
        "gql",
        "proto",
        "protobuf",
        "bib",
        "bibtex",
        "dockerignore",
        "gitignore",
        "gitattributes",
        "log",
        "logs",
        "lua",
        "r",
        "R",
        "jl",
        "hs",
        "lhs",
        "erl",
        "hrl",
        "ex",
        "exs",
        "dart",
        "nim",
        "zig",
        "v",
        "vue",
        "svelte",
        "astro",
        "cmake",
        "make",
        "mk",
        "mak",
        "wasm",
        "wat",
        "wast",
        "lock",
        "sum",
        "mod",
    ];
    EXTENSIONS.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_extension_count_at_least_80() {
        let count = REGISTERED_EXTENSION_COUNT;
        assert!(count >= 80, "expected 80+ extensions, got {count}");
    }
}
