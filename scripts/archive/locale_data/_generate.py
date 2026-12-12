#!/usr/bin/env python3
"""Generate locale_data/*.py translation tables."""
from __future__ import annotations

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
EN_PATH = ROOT / "locales" / "en" / "messages.json"
ZH_CN_PATH = ROOT / "locales" / "zh-CN" / "messages.json"
OUT_DIR = Path(__file__).resolve().parent

NATIVE = {
    "locale.en": "English",
    "locale.zh": "简体中文",
    "locale.zh_tw": "繁體中文",
    "locale.es": "Español",
    "locale.fr": "Français",
    "locale.de": "Deutsch",
    "locale.ja": "日本語",
    "locale.ko": "한국어",
    "locale.pt_br": "Português (Brasil)",
    "locale.ru": "Русский",
}


def load_json(path: Path) -> dict[str, str]:
    return json.loads(path.read_text(encoding="utf-8"))


def dict_to_py(var_name: str, data: dict[str, str], en_order: list[str]) -> str:
    lines = [f'{var_name}: dict[str, str] = {{']
    for key in en_order:
        val = data[key]
        lines.append(f'    {json.dumps(key, ensure_ascii=False)}: {json.dumps(val, ensure_ascii=False)},')
    lines.append("}")
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------------------
# Portuguese (Brazil) — VS Code aligned: Arquivo, Editar, Exibir, Desfazer, Refazer
# ---------------------------------------------------------------------------
PT_BR: dict[str, str] = {
    "app.title": "Photonix",
    "app.subtitle": "Editor de texto nativo de IA",
    "menu.file": "Arquivo",
    "menu.edit": "Editar",
    "menu.view": "Exibir",
    "menu.ai": "IA",
    "action.undo": "Desfazer",
    "action.redo": "Refazer",
    "action.toggle_theme": "Alternar tema",
    "action.toggle_language": "Alternar idioma",
    "action.ai_rewrite": "Reescrever seleção com IA",
    "action.ai_cancel": "Cancelar IA",
    "action.cut": "Recortar",
    "action.copy": "Copiar",
    "action.paste": "Colar",
    "action.select_all": "Selecionar tudo",
    "action.confirm": "Confirmar",
    "action.cancel": "Cancelar",
    "status.ready": "Pronto",
    "status.file_loading": "Abrindo {name}… {percent}% — clique para cancelar",
    "status.large_file_mode": "Arquivo grande · destaque na janela visível",
    "status.huge_file_mode": "Arquivo enorme · renderização rápida",
    "status.large_file_disabled": "Desativado: destaque em todo o arquivo, LSP, IA, correspondência de parênteses, conclusão fantasma, visualização na barra lateral, esquema/legendas, backup automático",
    "status.backup_skipped_oversized": "Backup ao sair ignorado: arquivo excede 16 MiB",
    "status.huge_file_disabled": "Desativado: destaque, quebra de linha, LSP, IA, parênteses, fantasma, visualização na barra lateral, esquema/legendas, backup; busca apenas literal",
    "status.huge_file_wrap_viewport_only": "Quebra de linha ativada (somente janela visível)",
    "status.ai_rewrite_select_range": "Selecione texto ou posicione o cursor em um intervalo para reescrever",
    "status.ai_rewrite_over_cap": "Seleção muito grande — reduza o intervalo ou selecione menos texto",
    "status.large_file_click_enable": "Clique para ativar destaque",
    "status.large_file_click_cycle": "Clique para alternar substituições de recursos",
    "status.override.highlight": "Dest.",
    "status.override.wrap": "Quebra",
    "status.override.lsp": "LSP",
    "status.override.ai": "IA",
    "status.override.bracket": "()",
    "status.override.minimap": "Mapa",
    "status.override.outline": "Esquema",
    "status.override.backup": "Backup",
    "status.override.regex": "Regex",
    "status.override.preview": "Visual.",
    "status.large_file_override_on": "Substituição de destaque ativada",
    "status.large_file_ai_disabled": "Reescrita com IA desativada no modo de arquivo grande",
    "status.huge_file_transform_disabled": "Transformações de buffer inteiro desativadas no modo de arquivo enorme",
    "settings.large_file.title": "Limites de arquivos grandes",
    "settings.large_file.lines": "Arquivo grande (linhas)",
    "settings.large_file.mb": "Arquivo enorme (MB)",
    "settings.large_file.huge_lines": "Arquivo enorme (linhas)",
    "settings.large_file.suppress_huge_warning": "Não avisar ao abrir arquivos de 2 GB ou mais",
    "dialog.huge_file.title": "Abrir arquivo muito grande?",
    "dialog.huge_file.body": "Este arquivo tem pelo menos 2 GB. Abri-lo pode ser lento ou falhar em sistemas com pouca memória. Continuar?",
    "dialog.huge_file.suppress_hint": "Sim = abrir · Não = cancelar · Cancelar = abrir e não perguntar novamente (ou desativar em Configurações).",
    "dialog.huge_file.suppress_title": "Não mostrar novamente?",
    "dialog.huge_file.suppress_body": "Ignorar este aviso para arquivos de 2 GB ou mais no futuro?",
    "dialog.huge_file.unsupported_32bit": "Arquivos >= 2 GB não são suportados em compilações de 32 bits",
    "sidebar.preview.disabled_large_file": "Visualização desativada para arquivos grandes (desempenho)",
    "status.plugin.no_selection": "Selecione texto JSON para formatar",
    "status.plugin.invalid_json": "JSON inválido",
    "status.ai_running": "IA em execução…",
    "status.ai_done": "IA concluída",
    "status.ai_cancelled": "IA cancelada",
    "status.ai_preview": "Visualização de IA — Ctrl+Enter aplicar, Esc cancelar",
    "status.find_none": "Nenhuma correspondência",
    "status.line_col": "Ln {line}, Col {col}",
    "status.theme": "Tema: {name}",
    "status.locale": "Idioma: {locale}",
    "error.generic": "Algo deu errado",
    "error.ai_failed": "Falha na reescrita com IA",
    "editor.placeholder": "Comece a digitar…",
    "theme.dark": "Escuro",
    "theme.light": "Claro",
    "theme.system": "Sistema",
    "theme.current": "Tema atual: {name}",
    "theme.preview": "Visualização",
    "theme.density": "Densidade da interface",
    "theme.density.default": "Padrão",
    "theme.density.compact": "Compacto",
    "locale.zh": "简体中文",
    "locale.en": "English",
    "locale.zh_tw": "繁體中文",
    "hint.shortcuts": "Ctrl+Z desfazer | Ctrl+Y refazer | Ctrl+T tema | Ctrl+L idioma | Ctrl+Shift+A IA",
    "workspace.none": "Nenhum workspace",
    "workspace.none_open": "Abra um workspace primeiro",
    "workspace.open": "Abrir workspace",
    "workspace.close": "Fechar workspace",
    "editor.untitled": "Sem título",
    "outline.title": "Esquema",
    "preview.title": "Visualização",
    "sidebar.file_tree": "Arquivos",
    "sidebar.open_docs": "Documentos abertos",
    "command.palette": "Paleta de comandos",
    "command.file.new": "Novo arquivo",
    "command.file.open": "Abrir arquivo",
    "command.file.save": "Salvar",
    "command.file.save_as": "Salvar como",
    "command.file.save_all": "Salvar tudo",
    "command.file.close_tab": "Fechar guia",
    "command.find.next": "Localizar próximo",
    "command.find.prev": "Localizar anterior",
    "command.find.replace_one": "Substituir",
    "command.find.replace_all": "Substituir tudo",
    "command.find.workspace": "Localizar no workspace",
    "command.goto_line": "Ir para linha",
    "command.bookmark.next": "Próximo marcador",
    "command.bookmark.prev": "Marcador anterior",
    "command.open.terminal": "Abrir terminal",
    "command.open.folder": "Abrir pasta contenedora",
    "command.logs.export": "Exportar logs",
    "command.focus.toggle": "Alternar modo de foco",
    "command.settings.open": "Configurações",
    "command.recent.files": "Arquivos recentes",
    "command.transform.uppercase": "Maiúsculas",
    "command.transform.lowercase": "Minúsculas",
    "command.transform.titlecase": "Capitalizar palavras",
    "command.transform.sort_lines": "Ordenar linhas",
    "command.transform.trim_lines": "Aparar linhas",
    "command.transform.delete_empty": "Excluir linhas vazias",
    "command.transform.dedupe": "Remover linhas duplicadas",
    "command.ai.workspace": "Comando de IA do workspace",
    "dialog.unsaved.title": "Alterações não salvas",
    "dialog.unsaved.body": "Salvar antes de fechar?",
    "dialog.unsaved.save": "Salvar",
    "dialog.unsaved.discard": "Descartar",
    "dialog.unsaved.cancel": "Cancelar",
    "dialog.backup_conflict.title": "Arquivo alterado no disco",
    "dialog.backup_conflict.body": "Manter backup não salvo ou recarregar do disco?",
    "dialog.backup_conflict.keep": "Manter backup",
    "dialog.backup_conflict.load_disk": "Carregar do disco",
    "dialog.reopen.unsaved_body": "Reabrir com codificação diferente? Alterações não salvas podem ser perdidas.",
    "settings.title": "Configurações",
    "settings.locale": "Idioma",
    "settings.theme": "Tema",
    "settings.appearance": "Aparência",
    "settings.appearance.system": "Seguir sistema",
    "settings.logging": "Registro",
    "settings.ai.provider": "Provedor de IA",
    "settings.ai.ghost": "Conclusão fantasma",
    "settings.ai.key": "Chave de API",
    "error.file_not_found": "Arquivo não encontrado",
    "error.open_failed": "Falha ao abrir arquivo",
    "error.save_failed": "Falha ao salvar arquivo",
    "error.outside_workspace": "Caminho fora do workspace",
    "error.readonly": "Este arquivo é somente leitura",
    "status.bad_encoding": "Erros de decodificação detectados — aberto como somente leitura para proteger o arquivo",
    "ai.preview.title": "Visualização de IA",
    "ai.preview.apply": "Aplicar",
    "ai.preview.reject": "Rejeitar",
    "ai.context.outline": "Esquema do documento incluído",
    "ai.ghost.hint": "Tab para aceitar sugestão",
    "portable.mode": "Modo portátil",
    "export.html": "Exportar HTML",
    "export.pdf": "Exportar PDF",
    "export.pdf.failed": "Falha na exportação de PDF",
    "chat.title": "Chat de IA",
    "chat.toggle": "Alternar painel de chat",
    "chat.input.placeholder": "Pergunte à IA… use @ para mencionar arquivos",
    "chat.mention.hint": "Use @ para mencionar arquivos",
    "chat.mention.file": "Mencionar arquivo atual",
    "chat.new": "Novo chat",
    "chat.send": "Enviar",
    "chat.user": "Você",
    "chat.assistant": "IA",
    "chat.system_prompt": "Você é um assistente de escrita útil. Responda em Markdown para facilitar a leitura. Quando um workspace estiver aberto, o contexto do sistema inclui o caminho raiz e os arquivos de nível superior — trate \"este diretório\" / \"o workspace\" como essa raiz. As mensagens do usuário podem incluir o documento do editor atual; responda com base nas ferramentas do workspace e no conteúdo anexado, não em caminhos não relacionados.",
    "chat.document_context_header": "Documento atual: {file_label}",
    "chat.agent.toggle": "Alternar modo agente do chat",
    "chat.mode.consult": "Consulta",
    "chat.mode.agent": "Agente",
    "agent.permission.title": "Permitir ação da ferramenta?",
    "agent.permission.hint": "Esta ferramenta deseja alterar arquivos no seu workspace.",
    "agent.permission.once": "Permitir uma vez",
    "agent.permission.always": "Sempre permitir",
    "agent.permission.reject": "Rejeitar",
    "settings.ai.agent": "Ativar agente do workspace (chamada de ferramentas)",
    "settings.ai.agent_auto_allow_read": "Permitir automaticamente ferramentas de leitura do agente",
    "settings.ai.agent_max_steps": "Máximo de etapas do agente",
    "settings.ai.agent_permissions": "Regras de permissão sempre permitidas",
    "settings.ai.agent_permissions_empty": "(nenhuma para este workspace)",
    "settings.ai.agent_permissions_clear": "Limpar regras de permissão sempre permitidas",
    "settings.ai.agent_tools_hint": "O agente requer um modelo compatível com chamada de funções",
    "agent.cancel": "Cancelar execução do agente",
    "agent.scope.title": "Iniciar agente do workspace?",
    "agent.scope.hint": "O agente pode ler e modificar arquivos dentro deste workspace. Abaixo estão os arquivos no escopo (documentos abertos e caminhos mencionados na sua mensagem).",
    "agent.scope.workspace": "Workspace",
    "agent.scope.open_files": "Documentos abertos",
    "agent.scope.in_scope": "Arquivos no escopo",
    "agent.scope.touched": "Arquivos alterados nesta rodada",
    "agent.scope.confirm": "Iniciar agente",
    "status.ai_agent": "IA: agente",
    "status.ai_agent_busy": "IA: agente ocupado",
    "error.chat_failed": "Falha no chat",
    "preview.markdown": "Visualização Markdown",
    "preview.toggle": "Alternar visualização",
    "preview.back_to_source": "Voltar ao código-fonte",
    "macro.record": "Iniciar gravação de macro",
    "macro.play": "Reproduzir macro",
    "snippets.title": "Snippets",
    "status.encoding": "Codificação: {name}",
    "status.eol": "Fim de linha: {name}",
    "status.workspace": "Workspace: {name}",
    "status.language": "Idioma: {name}",
    "status.modified": "Modificado",
    "create.mode": "Modo criar",
    "craft.mode": "Modo craft",
    "find.query": "Localizar: {query}",
    "find.replace": "Substituir: {text}",
    "find.label": "Localizar",
    "find.replace_label": "Substituir",
    "find.placeholder": "Localizar…",
    "find.replace_placeholder": "Substituir por…",
    "search.dialog.title": "Localizar / Substituir",
    "search.tab.find": "Localizar",
    "search.tab.replace": "Substituir",
    "search.tab.files": "Localizar em arquivos",
    "search.tab.project": "Localizar no projeto",
    "search.tab.mark": "Marcar",
    "search.mode.group": "Modo de busca",
    "search.mode.normal": "Normal",
    "search.mode.extended": "Estendido",
    "search.mode.regex": "Expressão regular",
    "search.option.backward": "Buscar para trás",
    "search.option.whole_word": "Coincidir palavra inteira",
    "search.option.match_case": "Coincidir maiúsculas e minúsculas",
    "search.option.wrap": "Buscar em loop",
    "search.option.in_selection": "Na seleção",
    "search.option.regex_dot_nl": "Ponto coincide com nova linha",
    "search.option.recurse": "Em subpastas",
    "search.directory.label": "Diretório",
    "search.directory.placeholder": "Diretório de busca…",
    "search.include.label": "Filtros",
    "search.include.placeholder": "*.rs;*.md",
    "search.exclude.label": "Excluir",
    "search.exclude.placeholder": "node_modules;target",
    "search.project.hint": "Buscar em todas as raízes do workspace atual",
    "search.project.roots": "Raízes do projeto",
    "search.mark.style": "Estilo de marca",
    "search.mark.color": "Estilo {n}",
    "search.action.find_next": "Localizar próximo",
    "search.action.count": "Contar",
    "search.action.find_all_current": "Localizar tudo no arquivo atual",
    "search.action.find_all_open": "Localizar tudo em documentos abertos",
    "search.action.find_all_files": "Localizar tudo",
    "search.action.cancel": "Cancelar",
    "search.action.replace_and_find": "Substituir e localizar próximo",
    "search.action.mark_all": "Marcar tudo",
    "search.action.clear_marks": "Limpar todas as marcas",
    "search.action.copy_marks": "Copiar texto marcado",
    "search.result.summary": "Localizar \"{query}\" ({files_matched} arquivos com {match_count} correspondências, {files_searched} arquivos pesquisados) [{mode}]",
    "search.result.file_matches": "{name} (correspondências: {count})",
    "search.result.truncated": "[resultados truncados]",
    "search.status.count": "{count} correspondências",
    "search.status.searching": "Buscando…",
    "search.status.done": "Busca concluída",
    "search.status.stale": "Documento alterado — substituição ignorada",
    "search.status.cancelled": "Busca cancelada",
    "search.status.marked": "Linhas correspondentes marcadas",
    "search.status.cleared": "Marcas limpas",
    "search.status.copied": "Texto marcado copiado",
    "search.status.progress": "Buscando… {files} arquivos, {matches} correspondências — {file}",
    "search.status.truncated": "Busca concluída (resultados truncados no limite)",
    "search.status.files_skipped": "Busca concluída ({files} arquivos grandes ignorados, {lines} linhas longas)",
    "search.status.query_too_long": "Consulta muito longa (máx. {max} caracteres)",
    "goto.prompt": "Ir para linha",
    "prompt.search_query": "Consulta de busca",
    "editor.default_filename": "sem_titulo.txt",
    "dialog.logs.export_confirm": "Exportar logs",
    "dialog.logs.export_body": "Os logs podem conter caminhos e metadados. Continuar?",
    "welcome.title": "Bem-vindo ao Photonix",
    "welcome.subtitle": "Abra um workspace ou arquivo para começar",
    "welcome.recent_workspaces": "Workspaces recentes",
    "welcome.recent_files": "Arquivos recentes",
    "welcome.pick_language": "Escolher idioma da interface",
    "welcome.pick_language_zh": "简体中文",
    "welcome.pick_language_en": "English",
    "command.palette.filter": "Filtrar comandos",
    "command.palette.placeholder": "Digite um comando…",
    "find.prompt": "Localizar",
    "find.replace_prompt": "Substituir por",
    "prompt.translate_target": "Idioma de destino",
    "status.macro_recording": "Gravando macro",
    "command.sync_scroll": "Alternar rolagem sincronizada",
    "command.line.duplicate": "Duplicar linha",
    "command.line.move_up": "Mover linha para cima",
    "command.line.move_down": "Mover linha para baixo",
    "command.line.merge": "Mesclar com a linha seguinte",
    "command.mark.toggle": "Alternar marca de linha",
    "command.view.whitespace": "Alternar exibição de espaços em branco",
    "command.view.indent": "Alternar guias de recuo",
    "command.macro.record": "Alternar gravação de macro",
    "command.column.insert": "Inserção em coluna",
    "command.line.split": "Dividir linha",
    "command.tail.toggle": "Alternar acompanhamento de cauda",
    "command.bookmark.copy": "Copiar linhas do marcador",
    "command.bookmark.cut": "Recortar linhas do marcador",
    "command.bookmark.delete": "Excluir linhas do marcador",
    "column.insert.prompt": "Texto a inserir em cada cursor",
    "settings.ai.tone": "Tom/estilo de IA",
    "settings.ai.tone.prompt": "Descreva o tom/estilo de escrita",
    "settings.ai.tone.edit": "Editar tom de IA",
    "settings.ai.provider.toggle": "Alternar provedor de IA",
    "settings.ai.ghost.toggle": "Alternar conclusão fantasma",
    "settings.appearance.toggle": "Alternar aparência (sistema/escuro)",
    "settings.ai.banned.prompt": "Palavras proibidas separadas por vírgula",
    "settings.ai.banned.edit": "Editar palavras proibidas",
    "settings.glossary.prompt": "Um termo=definição por linha",
    "settings.glossary.edit": "Editar glossário do workspace",
    "settings.not_set": "(não definido)",
    "settings.save": "Salvar configurações",
    "command.workspace.recent": "Abrir workspace recente",
    "command.find.toggle": "Alternar barra de localização",
    "command.ai.document": "Comando de IA do documento",
    "command.split.toggle": "Alternar visualização dividida",
    "command.ai.summarize": "Resumir com IA",
    "command.ai.translate": "Traduzir com IA",
    "task.title": "Tarefa",
    "task.checklist": "Lista de verificação",
    "task.edit": "Editar tarefa",
    "task.edit.title": "Título da tarefa",
    "task.edit.checklist": "Lista de verificação (um [ ] ou [x] por linha)",
    "preview.code": "Código",
    "template.weekly": "Modelo de relatório semanal",
    "template.release": "Modelo de notas de versão",
    "template.meeting": "Modelo de ata de reunião",
    "ai.prompt.summarize": "Resuma este documento de forma concisa no mesmo idioma.",
    "ai.prompt.translate": "Traduza todo o documento para {target}.",
    "dialog.ai.files_confirm": "Confirmar arquivos de IA do workspace",
    "dialog.ai.files_body": "Os seguintes arquivos serão enviados à IA:",
    "command.toggle_comment": "Alternar comentário de linha",
    "command.modified.next": "Próxima modificação",
    "command.modified.prev": "Modificação anterior",
    "command.file.reopen_encoding": "Reabrir com codificação",
    "command.select_between_brackets": "Selecionar entre colchetes",
    "dialog.ai.files_hint": "Clique nos arquivos para alternar inclusão. Até 8 arquivos serão enviados.",
    "dialog.ai.files_select_all": "Selecionar tudo",
    "dialog.ai.files_pick": "Escolher números de arquivo",
    "command.grammar.install": "Instalar pacote de gramática",
    "command.window.pin": "Alternar sempre visível",
    "command.ai.json_fix": "Corrigir JSON com IA",
    "command.ai.yaml_fix": "Corrigir YAML com IA",
    "command.ai.frontmatter": "Gerar frontmatter com IA",
    "command.ai.table_format": "Formatar tabela com IA",
    "command.ai.subtitle_proofread": "Revisar legendas com IA",
    "ai.prompt.json_fix": "Corrija a sintaxe e formatação JSON; produza apenas JSON válido.",
    "ai.prompt.yaml_fix": "Corrija a sintaxe e recuo YAML; produza apenas YAML válido.",
    "ai.prompt.frontmatter": "Gere frontmatter YAML apropriado para este documento Markdown.",
    "ai.prompt.table_format": "Formate tabelas Markdown com colunas alinhadas preservando o significado.",
    "ai.prompt.subtitle_proofread": "Revise o texto de legendas: pontuação, erros de digitação e formatação de timecode.",
    "subtitle.timeline.title": "Linha do tempo de legendas",
    "lsp.panel.title": "Diagnósticos LSP",
    "lsp.connecting": "Conectando ao servidor de linguagem…",
    "lsp.unavailable": "Servidor de linguagem indisponível (instale rust-analyzer para Rust)",
    "lsp.file_too_large": "Arquivo grande demais para sincronização LSP (limite de 4 MB)",
    "lsp.edit_too_large": "Edição grande demais para LSP; divida a alteração ou use um arquivo menor",
    "lsp.diagnostics.empty": "Nenhum diagnóstico",
    "command.lsp.hover": "Mostrar informações ao passar o mouse",
    "command.lsp.goto_definition": "Ir para definição",
    "command.lsp.format": "Formatar documento",
    "settings.keymap": "Predefinição de atalhos",
    "settings.ai.local": "Ollama local",
    "theme.high_contrast": "Alto contraste",
    "ai.style.tone": "Tom/estilo: {tone}",
    "ai.style.banned": "Evitar palavras: {words}",
    "command.workspace.add_root": "Adicionar raiz de workspace",
    "command.subtitle.merge": "Mesclar entrada de legenda",
    "command.subtitle.split": "Dividir entrada de legenda",
    "command.subtitle.shift_time": "Deslocar tempo de legenda",
    "subtitle.shift.prompt": "Deslocamento de tempo em milissegundos (positivo = mais tarde)",
    "settings.ai.local.url": "URL do Ollama",
    "settings.ai.local.url.edit": "Editar URL do Ollama",
    "settings.ai.local.url.prompt": "URL base da API Ollama",
    "settings.ai.local.model": "Modelo Ollama",
    "settings.ai.local.model.edit": "Editar modelo Ollama",
    "settings.ai.local.model.prompt": "Nome do modelo Ollama",
    "settings.editor.encoding": "Codificação padrão",
    "settings.editor.encoding.edit": "Alternar codificação padrão",
    "dialog.export.pdf_confirm": "Exportar PDF",
    "dialog.export.pdf_body": "Exportar Markdown atual para PDF. Continuar?",
    "export.pdf.too_large": "Documento grande demais para exportar como PDF",
    "export.too_large": "Documento excede 4 MB — salve como texto simples",
    "export.pdf.no_browser": "A exportação de PDF requer Microsoft Edge ou Google Chrome",
    "plugin.hello.title": "Plugin de exemplo",
    "plugin.hello.body": "Olá do plugin de exemplo do Photonix.",
    "find.next_hint": "F3 próximo",
    "action.ai_apply": "Aplicar alterações de IA",
    "action.ai_reject": "Rejeitar alterações de IA",
    "menu.help": "Ajuda",
    "menu.about": "Sobre o Photonix",
    "toolbar.more": "Mais ferramentas",
    "sidebar.collapse_all": "Recolher tudo",
    "sidebar.filter.placeholder": "Filtrar arquivos",
    "sidebar.hide": "Ocultar",
    "terminal.tab": "Terminal",
    "terminal.external_opened": "Aberto no terminal do sistema",
    "sidebar.tab.files": "Arquivos",
    "sidebar.tab.tasks": "Tarefas",
    "sidebar.tab.outline": "Esquema",
    "sidebar.tab.preview": "Visualização",
    "sidebar.tab.subtitles": "Legendas",
    "sidebar.tab.diagnostics": "Diagnósticos",
    "sidebar.tab.chat": "Chat",
    "settings.category.appearance": "Aparência",
    "settings.category.editor": "Editor",
    "settings.category.ai": "IA",
    "settings.category.workspace": "Workspace",
    "settings.category.shortcuts": "Atalhos",
    "settings.category.advanced": "Avançado",
    "settings.section.language": "Idioma",
    "settings.section.color": "Esquema de cores",
    "settings.user_themes.hint": "Coloque arquivos de tema TOML na pasta themes do diretório de configuração",
    "settings.section.indent": "Recuo",
    "settings.section.display": "Exibição",
    "settings.show_whitespace": "Mostrar espaços em branco",
    "settings.section.new_file": "Padrões de novo arquivo",
    "settings.section.long_line": "Proteção de linhas longas",
    "settings.section.long_line.hint": "Abrir documentos com linhas muito longas como somente leitura para evitar salvamentos acidentais",
    "settings.max_line_length": "Limite de linha longa (caracteres)",
    "settings.protect_over_long_lines": "Abrir como somente leitura quando houver linhas muito longas",
    "settings.section.provider": "Provedor de IA",
    "settings.section.cloud": "API na nuvem",
    "settings.section.cloud.empty": "Selecione DeepSeek ou OpenAI para configurar credenciais de API",
    "settings.ai.base_url": "URL base da API",
    "settings.ai.base_url.edit": "Editar URL da API",
    "settings.ai.base_url.prompt": "URL base de API compatível com OpenAI",
    "settings.section.agent": "Agente",
    "settings.section.style": "Estilo e limites",
    "settings.workspace.side_effect_hint": "Essas ações gravam imediatamente nos arquivos do workspace",
    "settings.keymap.hint": "Moderno: Ctrl+Shift+P paleta; Clássico: Ctrl+P paleta com atalhos diferentes",
    "settings.section.keymap_list": "Atalhos",
    "settings.section.tools": "Ferramentas",
    "settings.filter.placeholder": "Buscar configurações…",
    "settings.font.small": "Pequeno",
    "settings.font.medium": "Médio",
    "settings.font.large": "Grande",
    "settings.font_size": "Tamanho da fonte",
    "settings.insert_spaces": "Inserir espaços",
    "settings.word_wrap": "Quebra de linha",
    "settings.ai.enabled": "Ativar IA",
    "settings.ai.mock": "Desativado (simulação)",
    "settings.ai.mock.hint": "A simulação desativa chamadas de IA na nuvem para testes offline; ative IA com um provedor real para usar os recursos.",
    "settings.ai.openai_compat": "Compatível com OpenAI",
    "settings.save.failed": "Falha ao salvar configurações",
    "settings.keymap.modern": "Moderno",
    "settings.keymap.classic": "Clássico",
    "settings.logging.minimal": "Mínimo",
    "settings.logging.standard": "Padrão",
    "settings.logging.verbose": "Detalhado",
    "settings.shortcuts.hint": "Abra a paleta de comandos para a lista completa de atalhos.",
    "settings.workspace.ignore_hint": "Edite .photonixignore na raiz do workspace para controlar a indexação.",
    "settings.user_themes": "Temas do usuário",
    "settings.user_themes.empty": "Nenhum tema do usuário encontrado",
    "settings.plugins": "Extensões",
    "settings.plugins.empty": "Nenhuma extensão instalada",
    "settings.tab_size": "Tamanho da tabulação",
    "settings.editor.eol": "Fim de linha padrão",
    "settings.ai.model": "Modelo",
    "settings.ai.model.edit": "Editar modelo",
    "settings.ai.model.prompt": "Nome do modelo de IA",
    "settings.ai.key.edit": "Editar chave de API",
    "settings.ai.key.prompt": "Digite a chave de API",
    "settings.ai.key.empty": "Não configurado",
    "settings.ai.local.enabled": "Ativar modelo local",
    "settings.ai.local.override_hint": "Quando ativado, o Ollama local substitui o provedor na nuvem para todos os recursos de IA.",
    "settings.workspace.theme_override": "Usar substituição de tema do workspace",
    "welcome.pick_theme": "Escolher tema",
    "welcome.get_started": "Começar",
    "command.group.file": "Arquivo",
    "command.group.edit": "Editar",
    "command.group.view": "Exibir",
    "command.group.ai": "IA",
    "command.group.workspace": "Workspace",
    "command.group.export": "Exportar",
    "command.group.advanced": "Avançado",
    "command.group.editor": "Editor",
    "command.theme.toggle": "Alternar tema",
    "command.locale.toggle": "Alternar idioma",
    "command.normalize.lf": "Normalizar fim de linha (LF)",
    "command.normalize.crlf": "Normalizar fim de linha (CRLF)",
    "command.transform.tabs_to_spaces": "Converter tabulações em espaços",
    "command.transform.spaces_to_tabs": "Converter espaços em tabulações",
    "command.docs.toggle": "Alternar painel de documentação",
    "command.file.next_tab": "Próxima guia",
    "command.ai.apply": "Aplicar sugestão de IA",
    "command.ai.reject": "Rejeitar sugestão de IA",
    "command.editor.move_up": "Mover cursor para cima",
    "command.editor.move_down": "Mover cursor para baixo",
    "command.editor.page_up": "Page Up",
    "command.editor.page_down": "Page Down",
    "command.editor.select_all": "Selecionar tudo",
    "command.editor.select_next_occurrence": "Selecionar próxima ocorrência",
    "command.editor.select_all_occurrences": "Selecionar todas as ocorrências",
    "command.ghost.accept": "Aceitar conclusão fantasma",
    "context.ai.rewrite": "Reescrever com IA",
    "context.ai.summarize": "Resumir com IA",
    "context.ai.translate_zh": "Traduzir para chinês",
    "context.ai.translate_en": "Traduzir para inglês",
    "search.results.empty": "Nenhum resultado de busca",
    "search.results.title": "Resultados da busca",
    "search.results.close": "Fechar resultados",
    "command.raise_line_limit": "Aumentar limite de linha longa e recarregar",
    "status.long_line_limit_raised": "Limite de comprimento de linha aumentado para {n}; recarregado",
    "search.result.more_collapsed": "… e mais {count} correspondências (recolher/expandir ou refinar consulta)",
    "search.result.more_capped": "… e mais {count} correspondências (lista limitada por desempenho)",
    "locale.auto": "Corresponder ao sistema",
    "locale.es": "Español",
    "locale.fr": "Français",
    "locale.de": "Deutsch",
    "locale.ja": "日本語",
    "locale.ko": "한국어",
    "locale.pt_br": "Português (Brasil)",
    "locale.ru": "Русский",
    "search.result.line": "Linha {line}:",
    "dialog.filter.text": "Texto",
    "error.save_failed_detail": "Falha ao salvar: {error}",
    "ai.prompt.rewrite": "Reescreva o seguinte texto:\n\n{text}",
    "ai.prompt.summarize_selection": "Resuma o seguinte texto:\n\n{text}",
    "ai.prompt.translate_selection": "Traduza o seguinte texto para {target}:\n\n{text}",
    "command.locale.pick": "Escolher idioma de exibição",
    "settings.search.aliases.language": "idioma locale español français deutsch 日本語 한국어 português русский",
}

# RU loaded from companion module to keep file sizes manageable
from _ru_data import RU  # noqa: E402

# Traditional Chinese conversion from zh-CN base
from opencc import OpenCC  # noqa: E402

_CC = OpenCC("s2twp")

TW_PHRASES = [
    ("跟随系统", "符合系統"),
    ("跟随系统", "符合系統"),
    ("简体中文", "簡體中文"),
    ("选择界面语言", "選擇顯示語言"),
    ("选择显示语言", "選擇顯示語言"),
    ("文件", "檔案"),
    ("文件夹", "資料夾"),
    ("保存", "儲存"),
    ("打开", "開啟"),
    ("撤销", "復原"),
    ("设置", "設定"),
    ("搜索", "搜尋"),
    ("预览", "預覽"),
    ("终端", "終端機"),
    ("插件", "外掛"),
    ("用户", "使用者"),
    ("窗口", "視窗"),
    ("信息", "資訊"),
    ("程序", "程式"),
    ("网络", "網路"),
    ("软件", "軟體"),
    ("制表符", "定位字元"),
    ("只读", "唯讀"),
    ("应用", "套用"),
    ("帮助", "說明"),
    ("导出", "匯出"),
    ("视图", "檢視"),
    ("关于", "關於"),
    ("日志", "日誌"),
    ("语言", "語言"),
    ("主题", "主題"),
    ("外观", "外觀"),
    ("编辑器", "編輯器"),
    ("工作区", "工作區"),
    ("快捷键", "快捷鍵"),
    ("高级", "進階"),
    ("默认", "預設"),
    ("编码", "編碼"),
    ("换行", "換行"),
    ("字体", "字體"),
    ("过滤", "篩選"),
    ("筛选", "篩選"),
    ("标签", "分頁"),
    ("标签页", "分頁"),
    ("文档", "文件"),
    ("磁盘", "磁碟"),
    ("内存", "記憶體"),
    ("比特", "位元"),
    ("云", "雲"),
    ("云端", "雲端"),
    ("配置", "設定"),
    ("点击", "點擊"),
    ("发送", "傳送"),
    ("询问", "詢問"),
    ("查询", "查詢"),
    ("项目", "專案"),
    ("目录", "目錄"),
    ("路径", "路徑"),
    ("变量", "變數"),
    ("函数", "函式"),
    ("注释", "註解"),
    ("括号", "括號"),
    ("正则", "正則"),
    ("语法", "語法"),
    ("诊断", "診斷"),
    ("冲突", "衝突"),
    ("备份", "備份"),
    ("恢复", "還原"),
    ("加载", "載入"),
    ("卸载", "解除安裝"),
    ("安装", "安裝"),
    ("启用", "啟用"),
    ("禁用", "停用"),
    ("关闭", "關閉"),
    ("隐藏", "隱藏"),
    ("显示", "顯示"),
    ("错误", "錯誤"),
    ("失败", "失敗"),
    ("成功", "成功"),
    ("完成", "完成"),
    ("进行", "進行"),
    ("正在", "正在"),
    ("已经", "已經"),
    ("无法", "無法"),
    ("不会", "不會"),
    ("没有", "沒有"),
    ("这个", "這個"),
    ("那个", "那個"),
    ("这里", "這裡"),
    ("那里", "那裡"),
    ("当前", "目前"),
    ("整个", "整個"),
    ("范围", "範圍"),
    ("选区", "選取範圍"),
    ("选中", "選取"),
    ("选择", "選擇"),
    ("输入", "輸入"),
    ("输出", "輸出"),
    ("内容", "內容"),
    ("文本", "文字"),
    ("纯文本", "純文字"),
    ("字符", "字元"),
    ("字节", "位元組"),
    ("行数", "行數"),
    ("列", "欄"),
    ("栏", "列"),
    ("侧栏", "側欄"),
    ("面板", "面板"),
    ("命令", "命令"),
    ("操作", "操作"),
    ("确认", "確認"),
    ("取消", "取消"),
    ("继续", "繼續"),
    ("跳过", "跳過"),
    ("替换", "取代"),
    ("查找", "尋找"),
    ("寻找", "尋找"),
    ("结果", "結果"),
    ("摘要", "摘要"),
    ("翻译", "翻譯"),
    ("改写", "改寫"),
    ("修改", "修改"),
    ("编辑", "編輯"),
    ("新建", "新建"),
    ("创建", "建立"),
    ("删除", "刪除"),
    ("复制", "複製"),
    ("剪切", "剪下"),
    ("粘贴", "貼上"),
    ("全选", "全選"),
    ("重做", "重做"),
    ("撤销", "復原"),
    ("恢复", "還原"),
    ("欢迎", "歡迎"),
    ("开始", "開始"),
    ("使用", "使用"),
    ("最近", "最近"),
    ("全部", "全部"),
    ("另存为", "另存新檔"),
    ("另存为", "另存新檔"),
    ("便携", "可攜"),
    ("便携模式", "可攜模式"),
    ("幽灵", "幽靈"),
    ("提供商", "提供者"),
    ("模型", "模型"),
    ("密钥", "金鑰"),
    ("接口", "介面"),
    ("界面", "介面"),
    ("密度", "密度"),
    ("紧凑", "緊湊"),
    ("浅色", "淺色"),
    ("深色", "深色"),
    ("高对比", "高對比"),
    ("折叠", "摺疊"),
    ("展开", "展開"),
    ("大纲", "大綱"),
    ("字幕", "字幕"),
    ("任务", "工作"),
    ("检查清单", "核取清單"),
    ("周报", "週報"),
    ("会议", "會議"),
    ("纪要", "紀要"),
    ("模板", "範本"),
    ("报告", "報告"),
    ("版本", "版本"),
    ("说明", "說明"),
    ("关于 Photonix", "關於 Photonix"),
    ("更多工具", "更多工具"),
    ("系统", "系統"),
    ("系统终端", "系統終端機"),
    ("已在系统终端打开", "已在系統終端機開啟"),
    ("打开终端", "開啟終端機"),
    ("终端", "終端機"),
    ("Chat", "對話"),
    ("Agent", "Agent"),
    ("Mock", "Mock"),
    ("API Key", "API 金鑰"),
    ("API 地址", "API 位址"),
    ("API 基础 URL", "API 基礎 URL"),
    ("OpenAI 兼容", "OpenAI 相容"),
    ("Ollama 地址", "Ollama 位址"),
    ("Ollama API 地址", "Ollama API 位址"),
    ("Trim 行尾", "修剪行尾"),
    ("tail 跟随", "尾端跟隨"),
    ("Release Note", "版本說明"),
    ("Frontmatter", "Frontmatter"),
    ("LSP", "LSP"),
    ("JSON", "JSON"),
    ("YAML", "YAML"),
    ("Markdown", "Markdown"),
    ("PDF", "PDF"),
    ("HTML", "HTML"),
    ("Ctrl+Enter 应用", "Ctrl+Enter 套用"),
    ("应用 AI", "套用 AI"),
    ("应用", "套用"),
    ("拒绝", "拒絕"),
    ("你", "您"),
    ("用户说的", "使用者說的"),
    ("用户消息", "使用者訊息"),
    ("向 AI 提问", "向 AI 詢問"),
    ("提问", "詢問"),
    ("消息", "訊息"),
    ("文档内容", "文件內容"),
    ("文档级", "文件層級"),
    ("文档", "文件"),
    ("当前文档", "目前文件"),
    ("打开的文档", "開啟的檔案"),
    ("打开文档", "開啟檔案"),
    ("打开文件", "開啟檔案"),
    ("打开工作区", "開啟工作區"),
    ("打开所在文件夹", "開啟所在資料夾"),
    ("打开最近工作区", "開啟最近工作區"),
    ("打开 a workspace", "開啟工作區"),
    ("打开", "開啟"),
    ("关闭工作区", "關閉工作區"),
    ("关闭标签", "關閉分頁"),
    ("关闭", "關閉"),
    ("保存设置", "儲存設定"),
    ("保存文件", "儲存檔案"),
    ("保存", "儲存"),
    ("保存失败", "儲存失敗"),
    ("设置", "設定"),
    ("搜索设置", "搜尋設定"),
    ("搜索目录", "搜尋目錄"),
    ("搜索内容", "搜尋內容"),
    ("搜索完成", "搜尋完成"),
    ("搜索已取消", "搜尋已取消"),
    ("搜索", "搜尋"),
    ("预览", "預覽"),
    ("侧栏预览", "側欄預覽"),
    ("切换预览", "切換預覽"),
    ("Markdown 预览", "Markdown 預覽"),
    ("AI 预览", "AI 預覽"),
    ("主题预览", "主題預覽"),
    ("插件", "外掛"),
    ("未安装插件", "未安裝外掛"),
    ("Hello 插件", "Hello 外掛"),
    ("示例插件", "示例外掛"),
    ("终端", "終端機"),
    ("制表符宽度", "定位字元寬度"),
    ("制表符转空格", "定位字元轉空格"),
    ("空格转制表符", "空格轉定位字元"),
    ("只读", "唯讀"),
    ("以只读", "以唯讀"),
    ("只读打开", "唯讀開啟"),
    ("只读方式", "唯讀方式"),
    ("导出", "匯出"),
    ("导出日志", "匯出日誌"),
    ("导出 HTML", "匯出 HTML"),
    ("导出 PDF", "匯出 PDF"),
    ("帮助", "說明"),
    ("行 {line}，列 {col}", "行 {line}，欄 {col}"),
    ("列 {col}", "欄 {col}"),
    ("定位字符", "定位字元"),
    ("Tab 接受建议", "Tab 接受建議"),
    ("建议", "建議"),
    ("始终允许", "一律允許"),
    ("启动", "啟動"),
    ("启动 Agent", "啟動 Agent"),
    ("启动工作区 Agent", "啟動工作區 Agent"),
    ("繁體中文（預覽）", "繁體中文"),
    ("Match system", "符合系統"),
    ("Line {line}:", "第 {line} 行："),
    ("Text", "文字"),
    ("Failed to save: {error}", "儲存失敗：{error}"),
    ("Choose display language", "選擇顯示語言"),
    ("Rewrite the following text", "改寫以下文字"),
    ("Summarize the following text", "摘要以下文字"),
    ("Translate the following text", "將以下文字翻譯為"),
    ("language locale", "語言 介面"),
    ("… and {count} more matches (collapse/expand or refine query)", "… 還有 {count} 處符合（收合/展開或縮小查詢）"),
    ("… and {count} more matches (list capped for performance)", "… 還有 {count} 處符合（清單已達上限以確保效能）"),
]

ZH_CN_PATCH: dict[str, str] = {
    "locale.zh_tw": "繁體中文",
    "locale.auto": "跟随系统",
    "search.result.more_collapsed": "… 还有 {count} 处匹配（折叠/展开或缩小查询）",
    "search.result.more_capped": "… 还有 {count} 处匹配（列表已达上限以保证性能）",
    "search.result.line": "第 {line} 行：",
    "dialog.filter.text": "文本",
    "error.save_failed_detail": "保存失败：{error}",
    "ai.prompt.rewrite": "改写以下文本：\n\n{text}",
    "ai.prompt.summarize_selection": "摘要以下文本：\n\n{text}",
    "ai.prompt.translate_selection": "将以下文本翻译为 {target}：\n\n{text}",
    "command.locale.pick": "选择显示语言",
    "settings.search.aliases.language": "语言 界面  español français deutsch 日本語 한국어 português русский",
}


def to_traditional(text: str) -> str:
    out = _CC.convert(text)
    for old, new in TW_PHRASES:
        out = out.replace(old, new)
    return out


def build_zh_tw(zh_cn: dict[str, str], en: dict[str, str]) -> dict[str, str]:
    out: dict[str, str] = {}
    for key in en:
        if key in NATIVE:
            out[key] = NATIVE[key]
            continue
        base = zh_cn.get(key, en[key])
        val = to_traditional(base)
        out[key] = val
    # Force critical Traditional Chinese strings
    out["menu.file"] = "檔案"
    out["menu.edit"] = "編輯"
    out["menu.view"] = "檢視"
    out["action.undo"] = "復原"
    out["action.redo"] = "重做"
    out["command.file.save"] = "儲存"
    out["command.file.open"] = "開啟檔案"
    out["command.file.save_all"] = "全部儲存"
    out["command.open.terminal"] = "開啟終端機"
    out["command.open.folder"] = "開啟所在資料夾"
    out["command.settings.open"] = "設定"
    out["settings.title"] = "設定"
    out["settings.save"] = "儲存設定"
    out["settings.filter.placeholder"] = "搜尋設定…"
    out["settings.plugins"] = "外掛"
    out["settings.plugins.empty"] = "未安裝外掛"
    out["settings.tab_size"] = "定位字元寬度"
    out["settings.search.aliases.language"] = "語言 介面  español français deutsch 日本語 한국어 português русский"
    out["terminal.tab"] = "終端機"
    out["terminal.external_opened"] = "已在系統終端機開啟"
    out["plugin.hello.title"] = "Hello 外掛"
    out["error.readonly"] = "此檔案為唯讀"
    out["status.bad_encoding"] = "解碼出現錯誤，已以唯讀方式開啟以保護檔案"
    out["settings.protect_over_long_lines"] = "含超長行時以唯讀開啟"
    out["settings.section.long_line.hint"] = "開啟含超長行的檔案時可設為唯讀，防止誤儲存"
    out["menu.help"] = "說明"
    out["export.html"] = "匯出 HTML"
    out["export.pdf"] = "匯出 PDF"
    out["command.logs.export"] = "匯出日誌"
    out["dialog.export.pdf_confirm"] = "匯出 PDF"
    out["command.group.export"] = "匯出"
    out["ai.preview.apply"] = "套用"
    out["status.ai_preview"] = "AI 預覽 — Ctrl+Enter 套用，Esc 取消"
    out["locale.auto"] = "符合系統"
    out["locale.zh_tw"] = "繁體中文"
    out["search.result.line"] = "第 {line} 行："
    out["dialog.filter.text"] = "文字"
    out["error.save_failed_detail"] = "儲存失敗：{error}"
    out["command.locale.pick"] = "選擇顯示語言"
    out["search.result.more_collapsed"] = "… 還有 {count} 處符合（收合/展開或縮小查詢）"
    out["search.result.more_capped"] = "… 還有 {count} 處符合（清單已達上限以確保效能）"
    out["preview.title"] = "預覽"
    out["preview.markdown"] = "Markdown 預覽"
    out["preview.toggle"] = "切換預覽"
    out["theme.preview"] = "預覽"
    out["sidebar.tab.preview"] = "預覽"
    out["status.override.preview"] = "預覽"
    out["ai.preview.title"] = "AI 預覽"
    out["sidebar.preview.disabled_large_file"] = "大檔案已關閉預覽以提升效能"
    out["status.line_col"] = "行 {line}，欄 {col}"
    out["chat.system_prompt"] = (
        "您是一位簡潔的寫作助手。請用 Markdown 格式回答，便於閱讀。當工作區已開啟時，"
        "系統上下文會包含工作區根路徑與頂層檔案列表——使用者說的「這個目錄」「工作區」均指該根目錄。"
        "請基於工作區與附帶內容回答，不要分析無關路徑。使用者訊息末尾可能附帶目前編輯器中的文件內容。"
    )
    out["ai.prompt.rewrite"] = "改寫以下文字：\n\n{text}"
    out["ai.prompt.summarize_selection"] = "摘要以下文字：\n\n{text}"
    out["ai.prompt.translate_selection"] = "將以下文字翻譯為 {target}：\n\n{text}"
    out["ai.prompt.summarize"] = "用相同語言簡潔摘要本文件。"
    out["ai.prompt.translate"] = "將整篇文件翻譯為{target}。"
    out["ai.prompt.json_fix"] = "修復 JSON 語法與格式，僅輸出有效 JSON。"
    out["ai.prompt.yaml_fix"] = "修復 YAML 語法與縮排，僅輸出有效 YAML。"
    out["ai.prompt.frontmatter"] = "為 Markdown 文件產生合適的 YAML frontmatter。"
    out["ai.prompt.table_format"] = "整理文件中的 Markdown 表格，對齊欄並保持語意。"
    out["ai.prompt.subtitle_proofread"] = "校對字幕文字：修正標點、錯字與時間碼格式，保持條目結構。"
    out["command.transform.tabs_to_spaces"] = "定位字元轉空格"
    out["command.transform.spaces_to_tabs"] = "空格轉定位字元"
    out["command.group.file"] = "檔案"
    out["command.file.close_tab"] = "關閉分頁"
    out["command.file.next_tab"] = "下一個分頁"
    out["command.find.toggle"] = "切換尋找列"
    out["find.label"] = "尋找"
    out["find.placeholder"] = "輸入尋找內容…"
    out["find.prompt"] = "尋找"
    out["search.dialog.title"] = "尋找/取代"
    out["search.tab.find"] = "尋找"
    out["search.tab.files"] = "檔案尋找"
    out["search.tab.project"] = "專案尋找"
    out["search.directory.placeholder"] = "搜尋目錄…"
    out["search.project.hint"] = "在目前工作區的所有根目錄中搜尋"
    out["search.action.find_next"] = "尋找下一個"
    out["search.action.find_all_current"] = "在目前檔案中尋找"
    out["search.action.find_all_open"] = "在所有開啟檔案中尋找"
    out["search.action.find_all_files"] = "尋找全部"
    out["search.action.replace_and_find"] = "取代並尋找下一個"
    out["search.status.searching"] = "正在搜尋…"
    out["search.status.done"] = "搜尋完成"
    out["search.status.cancelled"] = "搜尋已取消"
    out["search.status.progress"] = "正在搜尋… 已掃描 {files} 個檔案，{matches} 處符合 — {file}"
    out["search.status.truncated"] = "搜尋完成（結果已達上限並截斷）"
    out["search.status.files_skipped"] = "搜尋完成（跳過 {files} 個大檔案，{lines} 條超長行）"
    out["search.status.query_too_long"] = "尋找內容過長（最多 {max} 個字元）"
    out["search.results.empty"] = "無搜尋結果"
    out["search.results.title"] = "搜尋結果"
    out["prompt.search_query"] = "搜尋內容"
    out["workspace.open"] = "開啟工作區"
    out["workspace.close"] = "關閉工作區"
    out["workspace.none_open"] = "請先開啟工作區"
    out["command.workspace.recent"] = "開啟最近工作區"
    out["welcome.pick_language"] = "選擇顯示語言"
    out["welcome.pick_language_zh"] = "簡體中文"
    out["welcome.title"] = "歡迎使用 Photonix"
    out["settings.user_themes"] = "使用者主題"
    out["settings.user_themes.empty"] = "未找到使用者主題"
    out["settings.logging"] = "日誌"
    out["settings.category.advanced"] = "進階"
    out["settings.appearance.system"] = "符合系統"
    out["theme.system"] = "符合系統"
    out["hint.shortcuts"] = "Ctrl+Z 復原 | Ctrl+Y 重做 | Ctrl+T 主題 | Ctrl+L 語言 | Ctrl+Shift+A AI"
    out["command.file.save_as"] = "另存新檔"
    out["dialog.unsaved.body"] = "關閉前是否儲存？"
    out["dialog.reopen.unsaved_body"] = "將以新編碼重新開啟，未儲存的變更可能遺失。是否繼續？"
    out["error.open_failed"] = "開啟檔案失敗"
    out["error.save_failed"] = "儲存檔案失敗"
    out["export.pdf.failed"] = "PDF 匯出失敗"
    out["export.pdf.no_browser"] = "PDF 匯出需要 Microsoft Edge 或 Google Chrome"
    out["sidebar.open_docs"] = "已開啟檔案"
    out["sidebar.filter.placeholder"] = "篩選檔案"
    out["sidebar.tab.chat"] = "對話"
    out["portable.mode"] = "可攜模式"
    out["task.checklist"] = "核取清單"
    out["task.edit.checklist"] = "核取清單（每行 [ ] 或 [x]）"
    out["template.weekly"] = "週報範本"
    out["template.meeting"] = "會議紀要範本"
    out["agent.permission.always"] = "一律允許"
    out["agent.scope.confirm"] = "啟動 Agent"
    out["agent.scope.title"] = "啟動工作區 Agent？"
    out["agent.scope.open_files"] = "開啟的檔案"
    out["chat.input.placeholder"] = "向 AI 詢問… 使用 @ 提及檔案"
    out["chat.document_context_header"] = "目前文件：{file_label}"
    out["command.ai.document"] = "文件層級 AI 指令"
    out["command.docs.toggle"] = "切換文件面板"
    out["command.group.view"] = "檢視"
    out["settings.editor.encoding.edit"] = "切換預設編碼"
    out["settings.ai.key"] = "API 金鑰"
    out["settings.ai.key.edit"] = "編輯 API 金鑰"
    out["settings.ai.key.prompt"] = "輸入 API 金鑰"
    out["settings.ai.local.url"] = "Ollama 位址"
    out["settings.ai.local.url.edit"] = "編輯 Ollama 位址"
    out["settings.ai.local.url.prompt"] = "Ollama API 位址"
    out["settings.ai.base_url"] = "API 位址"
    out["settings.ai.base_url.edit"] = "編輯 API 位址"
    out["settings.ai.openai_compat"] = "OpenAI 相容"
    out["settings.section.cloud"] = "雲端 API"
    out["settings.section.cloud.empty"] = "選擇 DeepSeek 或 OpenAI 後可設定 API"
    out["settings.workspace.side_effect_hint"] = "以下操作會立即寫入工作區檔案"
    out["settings.workspace.ignore_hint"] = "可在工作區根目錄編輯 .photonixignore 以控制索引範圍。"
    out["settings.shortcuts.hint"] = "開啟命令面板以檢視完整快捷鍵清單。"
    out["dialog.huge_file.body"] = "此檔案至少 2 GB，在低記憶體系統上可能很慢或失敗。是否繼續？"
    out["dialog.huge_file.unsupported_32bit"] = "32 位元系統不支援開啟 2 GB 及以上檔案"
    out["status.file_loading"] = "正在開啟 {name}… {percent}% — 點擊取消"
    out["status.large_file_click_enable"] = "點擊啟用高亮"
    out["status.large_file_click_cycle"] = "點擊循環開啟受限功能"
    out["status.override.wrap"] = "換行"
    out["status.huge_file_transform_disabled"] = "超大檔案模式下已停用全文件變換"
    out["command.group.editor"] = "編輯器"
    out["settings.category.editor"] = "編輯器"
    out["plugin.hello.body"] = "來自 Photonix 示例外掛的問候。"
    return out


def main() -> None:
    en = load_json(EN_PATH)
    en_order = list(en.keys())
    zh_cn = load_json(ZH_CN_PATH)

    for key in NATIVE:
        PT_BR[key] = NATIVE[key]

    (OUT_DIR / "pt_br.py").write_text(dict_to_py("PT_BR", PT_BR, en_order), encoding="utf-8")

    for key in NATIVE:
        RU[key] = NATIVE[key]
    (OUT_DIR / "ru.py").write_text(dict_to_py("RU", RU, en_order), encoding="utf-8")

    zh_tw = build_zh_tw(zh_cn, en)
    (OUT_DIR / "zh_tw.py").write_text(dict_to_py("ZH_TW", zh_tw, en_order), encoding="utf-8")

    (OUT_DIR / "zh_cn_patch.py").write_text(
        dict_to_py("ZH_CN_PATCH", ZH_CN_PATCH, list(ZH_CN_PATCH.keys())),
        encoding="utf-8",
    )

    print(f"pt_br.py: {len(PT_BR)} keys")
    print(f"ru.py: {len(RU)} keys")
    print(f"zh_tw.py: {len(zh_tw)} keys")
    print(f"zh_cn_patch.py: {len(ZH_CN_PATCH)} keys")
    assert set(PT_BR) == set(en)
    assert set(RU) == set(en)
    assert set(zh_tw) == set(en)


if __name__ == "__main__":
    main()
