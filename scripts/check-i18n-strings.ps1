# Fail if app layer contains likely hardcoded user-visible strings.
$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

$patterns = @(
    '.child("',
    'format!("',
    'tool_button("',
    'set_title("',
    'set_description("'
)

$appRsFiles = Get-ChildItem -Path crates/app/src -Recurse -Filter "*.rs" -File
$hits = @()
foreach ($file in $appRsFiles) {
    $lineNo = 0
    $inTests = $false
    foreach ($line in [System.IO.File]::ReadLines($file.FullName, [System.Text.Encoding]::UTF8)) {
        $lineNo++
        $trimmed = $line.Trim()
        if ($trimmed -match '^#\[cfg\(test\)\]') { $inTests = $true }
        if ($inTests) { continue }
        if ($trimmed.StartsWith('//')) { continue }
        foreach ($p in $patterns) {
            if ($line.Contains($p)) {
                $hits += "$($file.FullName):${lineNo}:$line"
            }
        }
        if ($line -match '#[0-9a-fA-F]{6}') {
            $hits += "$($file.FullName):${lineNo}:$line"
        }
    }
}

# Allow known non-UI/technical exceptions (debug/ids, HTML/Markdown, CLI flags, symbols/glyphs)
$filtered = $hits | Where-Object {
    $_ -notmatch 'id\(' -and
    $_ -notmatch 'editor\.untitled' -and
    $_ -notmatch 'include_str!' -and
    $_ -notmatch 't\("' -and
    $_ -notmatch 'translate\("' -and
    $_ -notmatch 'photonix_i18n::t\("' -and
    $_ -notmatch 'set_title\(&t\("' -and
    $_ -notmatch 'set_description\(&t\("' -and
    $_ -notmatch 'format!\("\{\}' -and
    $_ -notmatch 'Selected excerpt' -and
    $_ -notmatch 'File content' -and
    $_ -notmatch 'Current document' -and
    $_ -notmatch 'Version \{version\}' -and
    $_ -notmatch 'to_hex\(' -and
    $_ -notmatch 'assets/' -and
    $_ -notmatch 'format!\("<(h\{level\}|p|li|code|strong|em|path|data)>' -and
    $_ -notmatch 'class=\\"language-' -and
    $_ -notmatch 'format!\("data:\{mime\}' -and
    $_ -notmatch 'format!\("--print-to-pdf=' -and
    $_ -notmatch 'format!\("cd /d ' -and
    $_ -notmatch 'format!\("start \\"' -and
    $_ -notmatch 'format!\("\{flag\},above"\)' -and
    $_ -notmatch 'format!\("path:' -and
    $_ -notmatch 'format!\("photonix-(dev-)?\{\}\.sock"' -and
    $_ -notmatch 'format!\("scrollbar-vtrack-' -and
    $_ -notmatch 'format!\("\{panel_id:\?\}"\)' -and
    $_ -notmatch 'format!\("(user|err|asst)_\{index\}"\)' -and
    $_ -notmatch 'format!\("\{name\}/"\)' -and
    $_ -notmatch 'format!\("\.\{ext\}"\)' -and
    $_ -notmatch 'format!\("/\{\}"' -and
    $_ -notmatch 'format!\("\{trimmed\}\.txt"\)' -and
    $_ -notmatch 'format!\("\{k\} = \{s:\?\}' -and
    $_ -notmatch 'format!\("\{:>width' -and
    $_ -notmatch 'format!\("\{:.0\}"' -and
    $_ -notmatch 'format!\("\{e\}"\)' -and
    $_ -notmatch 'format!\("\{pos_text\} \(\{sel_text\}\)"\)' -and
    $_ -notmatch 'format!\("\{num\}\."' -and
    $_ -notmatch 'format!\("- \{text\}"\)' -and
    $_ -notmatch 'format!\("\{num\}\. \{text\}"\)' -and
    $_ -notmatch 'format!\("\[(x| )\] \{\}"' -and
    $_ -notmatch 'format!\("\[\{\}\] \{\}"' -and
    $_ -notmatch 'format!\("HEX \(' -and
    $_ -notmatch 'format!\("\{base\} \(' -and
    $_ -notmatch 'format!\("\{head\}\.\.\.\{tail\}"\)' -and
    $_ -notmatch 'format!\("\{truncated\}…"\)' -and
    $_ -notmatch 'format!\("\{first_block\}' -and
    $_ -notmatch 'format!\("\{prefix\}' -and
    $_ -notmatch 'format!\("\{before\}' -and
    $_ -notmatch 'format!\("\{header\}' -and
    $_ -notmatch 'format!\("\{snippet\}' -and
    $_ -notmatch 'format!\("\\n\\n\(End of file' -and
    $_ -notmatch 'format!\("\{preview\}\\n\(Truncated' -and
    $_ -notmatch 'format!\("L\{start\}' -and
    $_ -notmatch 'format!\("Tone/style:' -and
    $_ -notmatch 'format!\("From \{label\}:' -and
    $_ -notmatch 'format!\("\{current_page\} / \{total_pages\}"\)' -and
    $_ -notmatch 'format!\("\{img_w\} × \{img_h\} px"\)' -and
    $_ -notmatch 'format!\("\{zoom_pct\}%"\)' -and
    $_ -notmatch 'format!\("\{:.0\}%"' -and
    $_ -notmatch 'format!\("\{bytes\} B"|format!\("\{:.1\} KB"|format!\("\{:.2\} MB"' -and
    $_ -notmatch 'format!\("\{perm\} · \{pat\}"\)' -and
    $_ -notmatch 'format!\("\{title\} \(\{count\}\)"\)' -and
    $_ -notmatch 'format!\("\{title_prefix\}-\{untitled_id\}"\)' -and
    $_ -notmatch 'format!\("v\{\}"|format!\("\{page\}"\)|format!\("\+\{\}"\)|format!\("-\{\}"\)' -and
    $_ -notmatch 'format!\("\{r\}\\n\{d\}"\)|format!\("\\n\{replacement\}"\)' -and
    $_ -notmatch 'format!\("Photonix \{\} is ready' -and
    $_ -notmatch '\.child\("(\.\.\.|✕|✓|—|P|−|\+|•|●|50%|200%|⟳ 90°|⏮|⏭|Ctrl\+C)"\)' -and
    $_ -notmatch 'unwrap_or_else\('
}

if ($filtered.Count -gt 0) {
    Write-Host "Possible hardcoded UI strings:"
    $filtered | ForEach-Object { Write-Host $_ }
    exit 1
}

# Scan Rust sources for t("key") / translate("key" usage vs English catalog
$enPath = "locales/en/messages.json"
if (-not (Test-Path $enPath)) {
    Write-Host "Missing $enPath"
    exit 1
}
$enJson = Get-Content $enPath -Raw -Encoding UTF8 | ConvertFrom-Json
$enKeys = [System.Collections.Generic.HashSet[string]]::new()
$enMap = @{}
foreach ($name in $enJson.PSObject.Properties.Name) {
    [void]$enKeys.Add($name)
    $enMap[$name] = [string]$enJson.$name
}

$usedKeys = [System.Collections.Generic.HashSet[string]]::new()
$rustFiles = Get-ChildItem -Path crates -Recurse -Filter "*.rs" -File
$keyPattern = '(?:\bt|\btranslate)\(\s*"([^"]+)"'
$keyAllowlist = @('utf-8', 'gbk', 'big5', 'shift_jis', 'windows-1252', 'utf-16le')
foreach ($file in $rustFiles) {
    if ($file.FullName -match '\\tests\\') { continue }
    $content = [System.IO.File]::ReadAllText($file.FullName, [System.Text.Encoding]::UTF8)
    if ([string]::IsNullOrEmpty($content)) { continue }
    foreach ($m in [regex]::Matches($content, $keyPattern)) {
        $key = $m.Groups[1].Value
        if ($key -notmatch '\.(one|other|few|many)$' -and $keyAllowlist -notcontains $key -and $key -notmatch '^nonexistent\.') {
            [void]$usedKeys.Add($key)
        }
    }
    foreach ($m in [regex]::Matches($content, 'title_key:\s*"([^"]+)"')) {
        [void]$usedKeys.Add($m.Groups[1].Value)
    }
    if ($file.Name -eq 'keymap.rs') {
        foreach ($m in [regex]::Matches($content, '\("command\.[^"]+", "([^"]+)",')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
        foreach ($m in [regex]::Matches($content, '\("workspace\.[^"]+", "([^"]+)",')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
        foreach ($m in [regex]::Matches($content, '\("preview\.[^"]+", "([^"]+)",')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
        foreach ($m in [regex]::Matches($content, '\("export\.[^"]+", "([^"]+)",')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
        foreach ($m in [regex]::Matches($content, '\("chat\.[^"]+", "([^"]+)",')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
        foreach ($m in [regex]::Matches($content, '\("action\.[^"]+", "([^"]+)",')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
        foreach ($m in [regex]::Matches($content, '\("(command\.group\.[^"]+)"')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
    }
    if ($file.Name -eq 'menu_bar.rs') {
        foreach ($m in [regex]::Matches($content, 'item\("([^"]+)",')) {
            [void]$usedKeys.Add($m.Groups[1].Value)
        }
    }
    if ($file.Name -eq 'status_bar.rs') {
        foreach ($m in [regex]::Matches($content, '"buffer\.language\.[a-z_]+"')) {
            [void]$usedKeys.Add($m.Groups[0].Value.Trim('"'))
        }
    }
}

$missingInEn = @($usedKeys | Where-Object { -not $enKeys.Contains($_) } | Sort-Object)
if ($missingInEn.Count -gt 0) {
    Write-Host "Rust i18n keys missing from locales/en/messages.json:"
    $missingInEn | ForEach-Object { Write-Host "  $_" }
    exit 1
}

# Keys allowed to stay identical to English in non-source locales (brands, abbreviations)
$leftoverAllowlist = [System.Collections.Generic.HashSet[string]]::new()
@(
    'app.title',
    'status.override.lsp', 'status.override.ai', 'status.override.regex',
    'status.override.highlight', 'status.override.wrap', 'status.override.preview',
    'status.override.minimap', 'status.override.outline', 'status.override.backup', 'status.override.bracket',
    'settings.ai.provider.deepseek', 'settings.ai.provider.openai', 'settings.ai.provider.ollama',
    'settings.ai.key', 'settings.ai.mock',
    'chat.mode.agent', 'chat.mode.consult', 'status.ai_agent',
    'search.exclude.placeholder', 'search.include.placeholder',
    'lsp.panel.title',
    'buffer.language.rust', 'buffer.language.javascript', 'buffer.language.typescript',
    'buffer.language.python', 'buffer.language.go', 'buffer.language.json',
    'buffer.language.yaml', 'buffer.language.toml', 'buffer.language.html',
    'buffer.language.css', 'buffer.language.java', 'buffer.language.c',
    'buffer.language.cpp', 'buffer.language.csharp', 'buffer.language.ruby',
    'buffer.language.php', 'buffer.language.markdown', 'buffer.language.shell',
    'buffer.language.sql',
    'preview.tab.markdown',
    'status.line_col'
) | ForEach-Object { [void]$leftoverAllowlist.Add($_) }

# Locale key parity across all embedded locales
$localeDirs = Get-ChildItem -Path "locales" -Directory | Where-Object { $_.Name -ne "_patches" }
$enKeysList = @($enJson.PSObject.Properties.Name | Sort-Object)

foreach ($dir in $localeDirs) {
    $file = Join-Path $dir.FullName "messages.json"
    if (-not (Test-Path $file)) {
        Write-Host "Missing locale file: $file"
        exit 1
    }
    $raw = Get-Content $file -Raw -Encoding UTF8
    $matches = [regex]::Matches($raw, '"([^"\\]+)"\s*:')
    $keys = @($matches | ForEach-Object { $_.Groups[1].Value })
    $unique = @($keys | Select-Object -Unique)
    if ($keys.Count -ne $unique.Count) {
        $dupes = $keys | Group-Object | Where-Object { $_.Count -gt 1 } | ForEach-Object { $_.Name }
        Write-Host "Duplicate JSON keys in ${file}: $($dupes -join ', ')"
        exit 1
    }
    $json = $raw | ConvertFrom-Json
    $keys = @($json.PSObject.Properties.Name | Sort-Object)
    if ($keys.Count -ne $enKeysList.Count) {
        Write-Host "Locale key count mismatch: en=$($enKeysList.Count) $($dir.Name)=$($keys.Count)"
        exit 1
    }
    $diff = Compare-Object $enKeysList $keys
    if ($diff) {
        Write-Host "Locale key parity failed for $($dir.Name)"
        $diff | ForEach-Object { Write-Host $_ }
        exit 1
    }

    # Empty values
    foreach ($prop in $json.PSObject.Properties) {
        if ([string]::IsNullOrWhiteSpace($prop.Value)) {
            Write-Host "Empty locale value: $($dir.Name)::$($prop.Name)"
            exit 1
        }
    }

    # Placeholder parity with English
    foreach ($prop in $enJson.PSObject.Properties) {
        $enVal = [string]$prop.Value
        $locVal = [string]$json.($prop.Name)
        $enPh = [regex]::Matches($enVal, '\{([^}]+)\}') | ForEach-Object { $_.Groups[1].Value } | Sort-Object
        $locPh = [regex]::Matches($locVal, '\{([^}]+)\}') | ForEach-Object { $_.Groups[1].Value } | Sort-Object
        $enPhStr = ($enPh -join ',')
        $locPhStr = ($locPh -join ',')
        if ($enPhStr -ne $locPhStr) {
            Write-Host "Placeholder mismatch $($dir.Name)::$($prop.Name): en=[$enPhStr] loc=[$locPhStr]"
            exit 1
        }
    }

    # Non-English locales must not ship untranslated English sentences
    if ($dir.Name -ne 'en') {
        foreach ($prop in $json.PSObject.Properties) {
            $key = $prop.Name
            if ($key.StartsWith('locale.') -or $key.StartsWith('welcome.pick_language')) { continue }
            if ($leftoverAllowlist.Contains($key)) { continue }
            $enVal = $enMap[$key]
            $locVal = [string]$prop.Value
            if ($locVal -ceq $enVal -and $enVal -match '[A-Za-z]{4,}') {
                Write-Host "Untranslated English in $($dir.Name)::$($key)"
                exit 1
            }
        }
    }
}

python (Join-Path $PSScriptRoot "collect-used-i18n-keys.py") --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "i18n string scan passed."
