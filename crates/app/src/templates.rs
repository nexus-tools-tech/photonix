//! Built-in writing templates (P1) and AI structured assistants.

use photonix_i18n::{current_locale, t, Locale};

pub fn template_body(id: &str) -> Option<&'static str> {
    template_body_for_locale(id, current_locale())
}

pub fn template_body_for_locale(id: &str, locale: Locale) -> Option<&'static str> {
    match id {
        "weekly" => match locale {
            Locale::ZhCn => Some("# 周报\n\n## 本周重点\n\n- \n\n## 下周计划\n\n- \n"),
            Locale::ZhTw => Some("# 週報\n\n## 本週重點\n\n- \n\n## 下週計劃\n\n- \n"),
            Locale::Ja => Some("# 週報\n\n## 今週のハイライト\n\n- \n\n## 来週の予定\n\n- \n"),
            Locale::Ko => Some("# 주간 보고서\n\n## 주요 성과\n\n- \n\n## 차주 계획\n\n- \n"),
            Locale::Es => Some("# Informe semanal\n\n## Puntos destacados\n\n- \n\n## Próxima semana\n\n- \n"),
            Locale::Fr => Some("# Rapport hebdomadaire\n\n## Points forts\n\n- \n\n## Semaine prochaine\n\n- \n"),
            Locale::De => Some("# Wochenbericht\n\n## Highlights\n\n- \n\n## Nächste Woche\n\n- \n"),
            Locale::PtBr => Some("# Relatório Semanal\n\n## Destaques\n\n- \n\n## Próxima semana\n\n- \n"),
            Locale::Ru => Some("# Еженедельный отчет\n\n## Основные моменты\n\n- \n\n## Следующая неделя\n\n- \n"),
            Locale::En => Some("# Weekly Report\n\n## Highlights\n\n- \n\n## Next week\n\n- \n"),
        },
        "release" => match locale {
            Locale::ZhCn => Some("# 发布说明\n\n## 新增\n\n- \n\n## 修复\n\n- \n"),
            Locale::ZhTw => Some("# 版本資訊\n\n## 新增\n\n- \n\n## 修復\n\n- \n"),
            Locale::Ja => Some("# リリースノート\n\n## 追加\n\n- \n\n## 修正\n\n- \n"),
            Locale::Ko => Some("# 릴리스 노트\n\n## 추가 항목\n\n- \n\n## 수정 항목\n\n- \n"),
            Locale::Es => Some("# Notas de la versión\n\n## Agregado\n\n- \n\n## Corregido\n\n- \n"),
            Locale::Fr => Some("# Notes de version\n\n## Ajouté\n\n- \n\n## Corrigé\n\n- \n"),
            Locale::De => Some("# Versionshinweise\n\n## Hinzugefügt\n\n- \n\n## Behoben\n\n- \n"),
            Locale::PtBr => Some("# Notas de Versão\n\n## Adicionado\n\n- \n\n## Corrigido\n\n- \n"),
            Locale::Ru => Some("# Примечания к выпуску\n\n## Добавлено\n\n- \n\n## Исправлено\n\n- \n"),
            Locale::En => Some("# Release Notes\n\n## Added\n\n- \n\n## Fixed\n\n- \n"),
        },
        "meeting" => match locale {
            Locale::ZhCn => Some("# 会议纪要\n\n**日期：** \n\n## 议程\n\n1. \n\n## 待办事项\n\n- [ ] \n"),
            Locale::ZhTw => Some("# 會議記錄\n\n**日期：** \n\n## 議程\n\n1. \n\n## 待辦事項\n\n- [ ] \n"),
            Locale::Ja => Some("# 議事録\n\n**日時：** \n\n## アジェンダ\n\n1. \n\n## アクションアイテム\n\n- [ ] \n"),
            Locale::Ko => Some("# 회의록\n\n**날짜:** \n\n## 안건\n\n1. \n\n## 할 일\n\n- [ ] \n"),
            Locale::Es => Some("# Notas de reunión\n\n**Fecha:** \n\n## Agenda\n\n1. \n\n## Acciones pendientes\n\n- [ ] \n"),
            Locale::Fr => Some("# Compte-rendu de réunion\n\n**Date :** \n\n## Ordre du jour\n\n1. \n\n## Actions\n\n- [ ] \n"),
            Locale::De => Some("# Besprechungsnotizen\n\n**Datum:** \n\n## Tagesordnung\n\n1. \n\n## Aufgaben\n\n- [ ] \n"),
            Locale::PtBr => Some("# Notas de Reunião\n\n**Data:** \n\n## Pauta\n\n1. \n\n## Itens de ação\n\n- [ ] \n"),
            Locale::Ru => Some("# Заметки со встречи\n\n**Дата:** \n\n## Повестка\n\n1. \n\n## Задачи\n\n- [ ] \n"),
            Locale::En => Some("# Meeting Notes\n\n**Date:** \n\n## Agenda\n\n1. \n\n## Action items\n\n- [ ] \n"),
        },
        _ => None,
    }
}

pub fn template_label(id: &str) -> String {
    match id {
        "weekly" => t("template.weekly"),
        "release" => t("template.release"),
        "meeting" => t("template.meeting"),
        _ => id.to_string(),
    }
}

pub fn template_entries() -> &'static [(&'static str, &'static str)] {
    let _ids = template_ids();
    &[
        ("template.weekly", "template.weekly"),
        ("template.release", "template.release"),
        ("template.meeting", "template.meeting"),
    ]
}

const TEMPLATE_IDS: &[&str] = &["weekly", "release", "meeting"];

pub fn template_ids() -> &'static [&'static str] {
    TEMPLATE_IDS
}

pub fn ai_structured_instruction(id: &str) -> Option<String> {
    let key = match id {
        "ai.json.fix" => "ai.prompt.json_fix",
        "ai.yaml.fix" => "ai.prompt.yaml_fix",
        "ai.frontmatter.generate" => "ai.prompt.frontmatter",
        "ai.table.format" => "ai.prompt.table_format",
        "ai.subtitle.proofread" => "ai.prompt.subtitle_proofread",
        _ => return None,
    };
    Some(t(key))
}

pub fn ai_structured_entries() -> &'static [(&'static str, &'static str)] {
    &[
        ("ai.json.fix", "command.ai.json_fix"),
        ("ai.yaml.fix", "command.ai.yaml_fix"),
        ("ai.frontmatter.generate", "command.ai.frontmatter"),
        ("ai.table.format", "command.ai.table_format"),
        ("ai.subtitle.proofread", "command.ai.subtitle_proofread"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_ids_match_entries() {
        assert_eq!(template_entries().len(), template_ids().len());
    }

    #[test]
    fn structured_assistants_have_instructions() {
        photonix_i18n::init(photonix_i18n::Locale::En);
        for (id, _) in ai_structured_entries() {
            assert!(ai_structured_instruction(id).is_some(), "missing {id}");
        }
    }

    #[test]
    fn template_body_supports_all_locales() {
        for &locale in Locale::all() {
            for &id in template_ids() {
                let body = template_body_for_locale(id, locale);
                assert!(body.is_some(), "missing template {id} for {:?}", locale);
            }
        }
        let zh_weekly = template_body_for_locale("weekly", Locale::ZhCn).unwrap();
        assert!(zh_weekly.contains("周报"));
        let en_weekly = template_body_for_locale("weekly", Locale::En).unwrap();
        assert!(en_weekly.contains("Weekly Report"));
    }
}
