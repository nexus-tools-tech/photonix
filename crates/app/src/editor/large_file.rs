//! Large-document rendering policy and per-feature gate matrix (N++ LargeFileRestriction).

use super::view::{LARGE_FILE_LINE_THRESHOLD, MINIMAP_WIDTH};

/// Maximum minimap buckets (virtual minimap samples the file uniformly).
pub const MINIMAP_BUCKET_COUNT: usize = 128;

/// Above this line count, use the most aggressive fast path.
pub const HUGE_FILE_LINE_THRESHOLD: usize = 50_000;

/// Notepad++-style large file byte threshold (~200MB).
pub const LARGE_FILE_BYTE_THRESHOLD: usize = 200 * 1024 * 1024;

/// x64 warning threshold (2GB).
pub const WARN_FILE_BYTE_THRESHOLD: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileScale {
    Normal,
    Large,
    Huge,
}

impl FileScale {
    pub fn from_line_count(lines: usize) -> Self {
        Self::from_line_count_with_thresholds(
            lines,
            LARGE_FILE_LINE_THRESHOLD,
            HUGE_FILE_LINE_THRESHOLD,
        )
    }

    pub fn from_line_count_with_thresholds(
        lines: usize,
        large_line_threshold: usize,
        huge_line_threshold: usize,
    ) -> Self {
        if lines >= huge_line_threshold {
            Self::Huge
        } else if lines >= large_line_threshold {
            Self::Large
        } else {
            Self::Normal
        }
    }

    pub fn from_buffer(lines: usize, bytes: usize) -> Self {
        Self::from_buffer_with_thresholds(
            lines,
            bytes,
            LARGE_FILE_LINE_THRESHOLD,
            LARGE_FILE_BYTE_THRESHOLD,
            HUGE_FILE_LINE_THRESHOLD,
        )
    }

    pub fn from_buffer_with_thresholds(
        lines: usize,
        bytes: usize,
        large_line_threshold: usize,
        large_byte_threshold: usize,
        huge_line_threshold: usize,
    ) -> Self {
        if bytes >= large_byte_threshold || lines >= huge_line_threshold {
            Self::Huge
        } else if lines >= large_line_threshold {
            Self::Large
        } else {
            Self::Normal
        }
    }

    pub fn uses_fast_rendering(self) -> bool {
        !matches!(self, Self::Normal)
    }

    /// Viewport-only syntax highlight (Large); Huge short-circuits entire pipeline.
    pub fn uses_viewport_highlight(self) -> bool {
        matches!(self, Self::Large)
    }

    pub fn skips_syntax_highlight(self) -> bool {
        matches!(self, Self::Huge)
    }

    pub fn skips_sidebar_preview(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    pub fn skips_center_preview(self) -> bool {
        false
    }

    pub fn skips_expensive_aux_refresh(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    /// Minimap is always painted. Large/Huge use idle virtual buckets, never a
    /// synchronous full-file 1:1 scan.
    pub fn skips_full_minimap_bars(self) -> bool {
        false
    }

    /// Skip 1:1 per-line idle bars; use `VirtualMinimap` (≤128 buckets) instead.
    pub fn skips_minimap_idle(self) -> bool {
        self.uses_virtual_minimap()
    }

    pub fn uses_virtual_minimap(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    pub fn skips_bracket_match(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    pub fn skips_ghost_completion(self) -> bool {
        matches!(self, Self::Huge)
    }

    pub fn skips_word_wrap(self) -> bool {
        matches!(self, Self::Huge)
    }

    pub fn skips_lsp(self) -> bool {
        matches!(self, Self::Huge)
    }

    pub fn skips_ai_rewrite(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    pub fn skips_outline_subtitle(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    pub fn skips_auto_backup(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    /// Defer syntax highlight while typing on large documents only.
    pub fn debounces_highlight_on_edit(self) -> bool {
        matches!(self, Self::Large | Self::Huge)
    }

    pub fn badge_label(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Large => Some("status.large_file_badge"),
            Self::Huge => Some("status.huge_file_badge"),
        }
    }

    pub fn restriction_label(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Large => Some("status.large_file_mode"),
            Self::Huge => Some("status.huge_file_mode"),
        }
    }

    /// Human-readable list of disabled features for status bar.
    pub fn disabled_features_label(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Large => Some("status.large_file_disabled"),
            Self::Huge => Some("status.huge_file_disabled"),
        }
    }
}

/// One-click temporary re-enable of gated features (plan §3.5 / 4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureOverrideKind {
    SyntaxHighlight,
    WordWrap,
    Lsp,
    AiRewrite,
    BracketMatch,
    Minimap,
    OutlineSubtitle,
    AutoBackup,
    RegexSearch,
    SidebarPreview,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FeatureOverrides {
    pub syntax_highlight: bool,
    pub word_wrap: bool,
    pub lsp: bool,
    pub ai_rewrite: bool,
    pub bracket_match: bool,
    pub minimap: bool,
    pub outline_subtitle: bool,
    pub auto_backup: bool,
    pub regex_search: bool,
    pub sidebar_preview: bool,
}

impl FeatureOverrideKind {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::SyntaxHighlight => 0,
            Self::WordWrap => 1,
            Self::Lsp => 2,
            Self::AiRewrite => 3,
            Self::BracketMatch => 4,
            Self::Minimap => 5,
            Self::OutlineSubtitle => 6,
            Self::AutoBackup => 7,
            Self::RegexSearch => 8,
            Self::SidebarPreview => 9,
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::SyntaxHighlight),
            1 => Some(Self::WordWrap),
            2 => Some(Self::Lsp),
            3 => Some(Self::AiRewrite),
            4 => Some(Self::BracketMatch),
            5 => Some(Self::Minimap),
            6 => Some(Self::OutlineSubtitle),
            7 => Some(Self::AutoBackup),
            8 => Some(Self::RegexSearch),
            9 => Some(Self::SidebarPreview),
            _ => None,
        }
    }
}

impl FeatureOverrides {
    pub fn toggle(&mut self, kind: FeatureOverrideKind) {
        match kind {
            FeatureOverrideKind::SyntaxHighlight => self.syntax_highlight = !self.syntax_highlight,
            FeatureOverrideKind::WordWrap => self.word_wrap = !self.word_wrap,
            FeatureOverrideKind::Lsp => self.lsp = !self.lsp,
            FeatureOverrideKind::AiRewrite => self.ai_rewrite = !self.ai_rewrite,
            FeatureOverrideKind::BracketMatch => self.bracket_match = !self.bracket_match,
            FeatureOverrideKind::Minimap => self.minimap = !self.minimap,
            FeatureOverrideKind::OutlineSubtitle => self.outline_subtitle = !self.outline_subtitle,
            FeatureOverrideKind::AutoBackup => self.auto_backup = !self.auto_backup,
            FeatureOverrideKind::RegexSearch => self.regex_search = !self.regex_search,
            FeatureOverrideKind::SidebarPreview => self.sidebar_preview = !self.sidebar_preview,
        }
    }

    pub fn forced(&self, kind: FeatureOverrideKind) -> bool {
        match kind {
            FeatureOverrideKind::SyntaxHighlight => self.syntax_highlight,
            FeatureOverrideKind::WordWrap => self.word_wrap,
            FeatureOverrideKind::Lsp => self.lsp,
            FeatureOverrideKind::AiRewrite => self.ai_rewrite,
            FeatureOverrideKind::BracketMatch => self.bracket_match,
            FeatureOverrideKind::Minimap => self.minimap,
            FeatureOverrideKind::OutlineSubtitle => self.outline_subtitle,
            FeatureOverrideKind::AutoBackup => self.auto_backup,
            FeatureOverrideKind::RegexSearch => self.regex_search,
            FeatureOverrideKind::SidebarPreview => self.sidebar_preview,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct GateContext {
    pub scale: FileScale,
    pub overrides: FeatureOverrides,
}

impl GateContext {
    pub fn skips_syntax_highlight(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::SyntaxHighlight) {
            return false;
        }
        self.scale.skips_syntax_highlight()
    }

    pub fn skips_word_wrap(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::WordWrap) {
            return false;
        }
        self.scale.skips_word_wrap()
    }

    /// Huge override: wrap only visible lines (+ overscan), not the whole file.
    pub fn word_wrap_viewport_only(self) -> bool {
        self.scale == FileScale::Huge && self.overrides.forced(FeatureOverrideKind::WordWrap)
    }

    pub fn skips_lsp(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::Lsp) {
            return false;
        }
        self.scale.skips_lsp()
    }

    pub fn skips_ai_rewrite(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::AiRewrite) {
            return false;
        }
        self.scale.skips_ai_rewrite()
    }

    pub fn skips_bracket_match(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::BracketMatch) {
            return false;
        }
        self.scale.skips_bracket_match()
    }

    pub fn skips_minimap_idle(self) -> bool {
        // Override must not force a 1:1 full-file scan on Large/Huge.
        self.scale.skips_minimap_idle()
    }

    pub fn allows_regex_search(self) -> bool {
        self.overrides.forced(FeatureOverrideKind::RegexSearch)
    }

    pub fn skips_outline_subtitle(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::OutlineSubtitle) {
            return false;
        }
        self.scale.skips_outline_subtitle()
    }

    pub fn skips_auto_backup(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::AutoBackup) {
            return false;
        }
        self.scale.skips_auto_backup()
    }

    pub fn skips_ghost_completion(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::AiRewrite) {
            return false;
        }
        self.scale.skips_ghost_completion()
    }

    pub fn skips_full_minimap_bars(self) -> bool {
        false
    }

    pub fn uses_virtual_minimap(self) -> bool {
        self.scale.uses_virtual_minimap()
    }

    pub fn skips_sidebar_preview(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::SidebarPreview) {
            return false;
        }
        self.scale.skips_sidebar_preview()
    }

    pub fn skips_center_preview(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::SidebarPreview) {
            return false;
        }
        self.scale.skips_center_preview()
    }

    pub fn skips_expensive_aux_refresh(self) -> bool {
        self.scale.skips_expensive_aux_refresh()
    }

    pub fn uses_viewport_highlight(self) -> bool {
        if self.overrides.forced(FeatureOverrideKind::SyntaxHighlight) {
            return self.scale != FileScale::Normal;
        }
        self.scale.uses_viewport_highlight()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MinimapBar {
    pub width_frac: f32,
}

/// Per-document minimap picture. Follows the tab, not the shared `EditorView`.
///
/// Paint may show a complete snapshot whose `version` is behind the buffer
/// (stale-while-revalidate) so a keystroke or tab switch never blanks the lane.
#[derive(Clone, Debug)]
pub struct MinimapSnapshot {
    pub version: u64,
    pub bars: std::sync::Arc<Vec<MinimapBar>>,
    pub complete: bool,
}

impl MinimapSnapshot {
    pub fn from_bars(version: u64, bars: Vec<MinimapBar>, complete: bool) -> Self {
        Self {
            version,
            bars: std::sync::Arc::new(bars),
            complete,
        }
    }

    pub fn is_fresh(&self, version: u64) -> bool {
        self.complete && self.version == version && !self.bars.is_empty()
    }

    /// Keep a finished picture on screen instead of flashing a partial rebuild.
    ///
    /// Only same-version rebuilds are retained. A new buffer version must be
    /// allowed to replace the lane immediately — otherwise an empty complete
    /// snapshot from a pending/placeholder buffer can block bird's-eye bars
    /// for the real file forever.
    pub fn should_retain_against(&self, incoming_version: u64, incoming_complete: bool) -> bool {
        incoming_version == self.version
            && !incoming_complete
            && self.complete
            && !self.bars.is_empty()
    }

    pub fn visible_bars(&self) -> Option<std::sync::Arc<Vec<MinimapBar>>> {
        if self.bars.is_empty() {
            None
        } else {
            Some(std::sync::Arc::clone(&self.bars))
        }
    }
}

/// Number of minimap bars used for a buffer (virtual buckets or 1:1).
pub fn minimap_bar_count(line_count: usize) -> usize {
    let line_count = line_count.max(1);
    if line_count <= MINIMAP_BUCKET_COUNT {
        line_count
    } else {
        MINIMAP_BUCKET_COUNT
    }
}

/// One bar per buffer line. Used for Normal-scale bird's-eye so paint does not
/// wait on idle (typing pause / wrap work would otherwise leave an empty lane).
pub fn one_to_one_minimap_bars(
    line_count: usize,
    line_len_at: impl Fn(usize) -> usize,
) -> Vec<MinimapBar> {
    let line_count = line_count.max(1);
    let max_len = (0..line_count).map(&line_len_at).max().unwrap_or(1).max(1);
    (0..line_count)
        .map(|i| MinimapBar {
            width_frac: bar_width_frac(line_len_at(i), max_len),
        })
        .collect()
}

/// Build minimap bars without scanning every line individually for huge files.
pub fn virtual_minimap_bars(
    line_count: usize,
    line_len_at: impl Fn(usize) -> usize,
) -> Vec<MinimapBar> {
    let line_count = line_count.max(1);
    if line_count <= MINIMAP_BUCKET_COUNT {
        let max_len = (0..line_count).map(&line_len_at).max().unwrap_or(1).max(1);
        return (0..line_count)
            .map(|i| {
                let len = line_len_at(i);
                MinimapBar {
                    width_frac: bar_width_frac(len, max_len),
                }
            })
            .collect();
    }

    let bucket_size = line_count.div_ceil(MINIMAP_BUCKET_COUNT);
    let mut bucket_maxes = Vec::with_capacity(MINIMAP_BUCKET_COUNT);
    for bucket in 0..MINIMAP_BUCKET_COUNT {
        let start = bucket * bucket_size;
        if start >= line_count {
            break;
        }
        let end = (start + bucket_size).min(line_count);
        let bucket_max = (start..end).map(&line_len_at).max().unwrap_or(0);
        bucket_maxes.push(bucket_max);
    }
    let global_max = bucket_maxes.iter().copied().max().unwrap_or(1).max(1);
    bucket_maxes
        .into_iter()
        .map(|len| MinimapBar {
            width_frac: bar_width_frac(len, global_max),
        })
        .collect()
}

pub(crate) fn bar_width_frac(len: usize, max_len: usize) -> f32 {
    if len == 0 {
        0.12
    } else {
        (len as f32 / max_len as f32).clamp(0.12, 1.0)
    }
}

pub fn minimap_bar_width_px(width_frac: f32) -> f32 {
    (MINIMAP_WIDTH - 10.0) * width_frac
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_scale_thresholds() {
        assert_eq!(FileScale::from_line_count(100), FileScale::Normal);
        assert_eq!(
            FileScale::from_line_count(LARGE_FILE_LINE_THRESHOLD),
            FileScale::Large
        );
        assert_eq!(
            FileScale::from_line_count(HUGE_FILE_LINE_THRESHOLD),
            FileScale::Huge
        );
    }

    #[test]
    fn huge_skips_highlight_and_wrap() {
        let scale = FileScale::Huge;
        assert!(scale.skips_syntax_highlight());
        assert!(scale.skips_word_wrap());
        assert!(scale.skips_lsp());
    }

    #[test]
    fn large_gate_matrix_matches_status_bar_policy() {
        let large = FileScale::Large;
        assert!(!large.skips_syntax_highlight());
        assert!(large.uses_viewport_highlight());
        assert!(!large.skips_word_wrap());
        assert!(!large.skips_lsp());
        assert!(large.skips_ai_rewrite());
        assert!(large.skips_bracket_match());
        assert!(!large.skips_ghost_completion());
        assert!(large.skips_sidebar_preview());
        assert!(large.skips_minimap_idle());
        assert!(large.uses_virtual_minimap());
        assert!(!large.skips_full_minimap_bars());
        assert!(large.skips_outline_subtitle());
        assert!(large.skips_auto_backup());
        assert!(large.disabled_features_label().is_some());
    }

    #[test]
    fn huge_gate_matrix_matches_status_bar_policy() {
        let huge = FileScale::Huge;
        assert!(huge.skips_syntax_highlight());
        assert!(huge.skips_word_wrap());
        assert!(huge.skips_lsp());
        assert!(huge.skips_ai_rewrite());
        assert!(huge.skips_bracket_match());
        assert!(huge.skips_ghost_completion());
        assert!(huge.skips_sidebar_preview());
        assert!(huge.skips_minimap_idle());
        assert!(huge.uses_virtual_minimap());
        assert!(!huge.skips_full_minimap_bars());
        assert!(huge.skips_outline_subtitle());
        assert!(huge.skips_auto_backup());
        assert!(huge.disabled_features_label().is_some());
    }

    #[test]
    fn minimap_override_does_not_force_one_to_one_scan_on_huge() {
        let mut overrides = FeatureOverrides::default();
        overrides.toggle(FeatureOverrideKind::Minimap);
        let gate = GateContext {
            scale: FileScale::Huge,
            overrides,
        };
        assert!(!gate.skips_full_minimap_bars());
        assert!(gate.uses_virtual_minimap());
        assert!(gate.skips_minimap_idle());
    }

    #[test]
    fn huge_virtual_minimap_is_capped_at_bucket_count() {
        use photonix_core::Buffer;

        let buf = Buffer::generate_lines(100_000);
        let bars = virtual_minimap_bars(buf.line_count(), |line| buf.line_len_chars(line));
        assert_eq!(bars.len(), MINIMAP_BUCKET_COUNT);
        assert!(bars
            .iter()
            .all(|b| b.width_frac > 0.0 && b.width_frac <= 1.0));
    }

    #[test]
    fn sidebar_preview_override_re_enables_on_huge() {
        let scale = FileScale::Huge;
        let mut overrides = FeatureOverrides::default();
        let gate = GateContext { scale, overrides };
        assert!(gate.skips_sidebar_preview());
        overrides.toggle(FeatureOverrideKind::SidebarPreview);
        let gate2 = GateContext { scale, overrides };
        assert!(!gate2.skips_sidebar_preview());
    }

    #[test]
    fn sidebar_preview_snippet_uses_prefix_not_full_materialize() {
        use crate::editor::prefix_chars;
        use crate::perf_counters::{materialization_count, reset_perf_counters};
        use photonix_core::Buffer;

        reset_perf_counters();
        let buf = Buffer::generate_lines(100_000);
        let snippet = prefix_chars(&buf, 8192);
        assert!(snippet.chars().count() <= 8192);
        assert!(snippet.contains("line"));
        assert_eq!(
            materialization_count(),
            0,
            "sidebar preview must use prefix_chars, not materialize_text"
        );
    }

    #[test]
    fn one_to_one_bars_follow_line_lengths() {
        let lens = [10usize, 0, 100, 40];
        let bars = one_to_one_minimap_bars(lens.len(), |i| lens[i]);
        assert_eq!(bars.len(), 4);
        assert!((bars[2].width_frac - 1.0).abs() < f32::EPSILON);
        assert!(bars[1].width_frac >= 0.08);
        assert!(bars[0].width_frac < bars[3].width_frac);
        assert!(bars[3].width_frac < bars[2].width_frac);
    }

    #[test]
    fn large_file_virtual_bars_are_capped_and_nonzero() {
        let n = 2_000usize;
        let bars = virtual_minimap_bars(n, |i| 8 + (i % 40));
        assert!(!bars.is_empty());
        assert!(bars.len() <= MINIMAP_BUCKET_COUNT);
        assert!(bars.iter().any(|b| b.width_frac > 0.08));
    }

    #[test]
    fn large_scale_minimap_snapshot_is_virtual() {
        use photonix_core::Buffer;

        let buf = Buffer::generate_lines(50_000);
        let bars = virtual_minimap_bars(buf.line_count(), |line| buf.line_len_chars(line));
        assert!(!bars.is_empty());
        assert!(bars.iter().any(|b| b.width_frac > 0.0));
    }

    #[test]
    fn complete_snapshot_is_fresh_only_for_matching_version() {
        let snap = MinimapSnapshot::from_bars(3, vec![MinimapBar { width_frac: 1.0 }], true);
        assert!(snap.is_fresh(3));
        assert!(!snap.is_fresh(4));
        let partial = MinimapSnapshot::from_bars(3, vec![MinimapBar { width_frac: 1.0 }], false);
        assert!(!partial.is_fresh(3));
        let empty = MinimapSnapshot::from_bars(3, Vec::new(), true);
        assert!(!empty.is_fresh(3));
    }

    #[test]
    fn incomplete_rebuild_does_not_replace_complete_picture() {
        let complete = MinimapSnapshot::from_bars(1, vec![MinimapBar { width_frac: 0.5 }], true);
        assert!(complete.should_retain_against(1, false));
        assert!(!complete.should_retain_against(1, true));
        let empty = MinimapSnapshot::from_bars(1, Vec::new(), true);
        assert!(!empty.should_retain_against(1, false));
    }

    #[test]
    fn new_buffer_version_replaces_stale_complete_snapshot() {
        let complete = MinimapSnapshot::from_bars(1, vec![MinimapBar { width_frac: 0.5 }], true);
        assert!(
            !complete.should_retain_against(2, false),
            "placeholder/old-tab complete bars must not block a new file's minimap"
        );
    }

    #[test]
    fn stale_snapshot_still_has_visible_bars() {
        let snap = MinimapSnapshot::from_bars(1, vec![MinimapBar { width_frac: 0.4 }], true);
        assert!(!snap.is_fresh(2));
        assert_eq!(snap.visible_bars().unwrap().len(), 1);
    }
}
