//! Tree-sitter AST symbol extractor.

use std::path::{Path, PathBuf};
use tree_sitter::{Language, Node, Parser};
use photonix_core::LanguageHint;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SymbolKind {
    File,
    Module,
    Namespace,
    Package,
    Class,
    Method,
    Property,
    Field,
    Constructor,
    Enum,
    Interface,
    Function,
    Variable,
    Constant,
    String,
    Number,
    Boolean,
    Array,
    Object,
    Key,
    Null,
    EnumMember,
    Struct,
    Event,
    Operator,
    TypeParameter,
    TypeAlias,
    Trait,
}

impl SymbolKind {
    pub fn badge(&self) -> &'static str {
        match self {
            SymbolKind::Function => "fn",
            SymbolKind::Method => "m",
            SymbolKind::Struct => "struct",
            SymbolKind::Class => "class",
            SymbolKind::Interface => "interface",
            SymbolKind::Trait => "trait",
            SymbolKind::Enum => "enum",
            SymbolKind::EnumMember => "variant",
            SymbolKind::Constant => "const",
            SymbolKind::TypeAlias => "type",
            SymbolKind::Module | SymbolKind::Namespace | SymbolKind::Package => "mod",
            SymbolKind::Variable => "var",
            SymbolKind::Property | SymbolKind::Field => "prop",
            SymbolKind::Constructor => "ctor",
            _ => "sym",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SymbolRecord {
    pub name: String,
    pub kind: SymbolKind,
    pub path: PathBuf,
    pub line: usize,             // 0-based
    pub col: usize,              // 0-based Unicode scalar char offset
    pub end_line: usize,         // 0-based
    pub end_col: usize,          // 0-based
    pub detail: Option<String>,
    pub container_name: Option<String>,
}

/// Extract top-level and nested declaration symbols from source text.
pub fn extract_symbols(path: &Path, text: &str, lang: LanguageHint) -> Vec<SymbolRecord> {
    let Some(language) = get_ts_language(lang) else {
        return Vec::new();
    };

    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return Vec::new();
    }

    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };

    let lines: Vec<&str> = text.lines().collect();
    let mut symbols = Vec::new();

    walk_iterative(tree.root_node(), text, &lines, path, lang, &mut symbols);
    symbols
}

fn get_ts_language(lang: LanguageHint) -> Option<Language> {
    match lang {
        LanguageHint::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
        LanguageHint::JavaScript => Some(tree_sitter_javascript::LANGUAGE.into()),
        LanguageHint::TypeScript => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        LanguageHint::Python => Some(tree_sitter_python::LANGUAGE.into()),
        LanguageHint::Go => Some(tree_sitter_go::LANGUAGE.into()),
        LanguageHint::C => Some(tree_sitter_c::LANGUAGE.into()),
        LanguageHint::Cpp => Some(tree_sitter_cpp::LANGUAGE.into()),
        LanguageHint::Java => Some(tree_sitter_java::LANGUAGE.into()),
        LanguageHint::CSharp => Some(tree_sitter_c_sharp::LANGUAGE.into()),
        LanguageHint::Ruby => Some(tree_sitter_ruby::LANGUAGE.into()),
        LanguageHint::Php => Some(tree_sitter_php::LANGUAGE_PHP.into()),
        LanguageHint::Shell => Some(tree_sitter_bash::LANGUAGE.into()),
        LanguageHint::Sql => Some(tree_sitter_sequel::LANGUAGE.into()),
        _ => None,
    }
}

fn byte_to_char_col(lines: &[&str], line: usize, byte_col: usize) -> usize {
    if line < lines.len() {
        let l = lines[line];
        let bound = byte_col.min(l.len());
        l[..bound].chars().count()
    } else {
        byte_col
    }
}

fn make_record(
    node: Node,
    name_node: Node,
    text: &str,
    lines: &[&str],
    path: &Path,
    kind: SymbolKind,
    container_name: Option<String>,
) -> SymbolRecord {
    let name = name_node
        .utf8_text(text.as_bytes())
        .unwrap_or("")
        .to_string();

    let start_pos = name_node.start_position();
    let end_pos = name_node.end_position();

    let line = start_pos.row;
    let col = byte_to_char_col(lines, line, start_pos.column);
    let end_line = end_pos.row;
    let end_col = byte_to_char_col(lines, end_line, end_pos.column);

    let detail = if node.start_position().row < lines.len() {
        Some(lines[node.start_position().row].trim().to_string())
    } else {
        None
    };

    SymbolRecord {
        name,
        kind,
        path: path.to_path_buf(),
        line,
        col,
        end_line,
        end_col,
        detail,
        container_name,
    }
}

fn walk_iterative(
    root: Node,
    text: &str,
    lines: &[&str],
    path: &Path,
    lang: LanguageHint,
    out: &mut Vec<SymbolRecord>,
) {
    let mut stack: Vec<(Node, Option<String>)> = Vec::with_capacity(128);
    stack.push((root, None));

    while let Some((node, container)) = stack.pop() {
        let kind = node.kind();
        let mut child_container = container.clone();
        let mut descend = true;

        match lang {
            LanguageHint::Rust => match kind {
                "function_item" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let s_kind = if container.is_some() {
                            SymbolKind::Method
                        } else {
                            SymbolKind::Function
                        };
                        out.push(make_record(node, name, text, lines, path, s_kind, container));
                    }
                    descend = false;
                }
                "struct_item" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Struct, container));
                    }
                    descend = false;
                }
                "enum_item" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Enum, container);
                        let enum_name = rec.name.clone();
                        out.push(rec);
                        let mut cursor = node.walk();
                        for child in node.children(&mut cursor) {
                            if child.kind() == "enum_variant_list" {
                                let mut v_cursor = child.walk();
                                for var in child.children(&mut v_cursor) {
                                    if var.kind() == "enum_variant" {
                                        if let Some(v_name) = var.child_by_field_name("name") {
                                            out.push(make_record(var, v_name, text, lines, path, SymbolKind::EnumMember, Some(enum_name.clone())));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    descend = false;
                }
                "trait_item" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Trait, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                "impl_item" => {
                    let impl_target = node
                        .child_by_field_name("type")
                        .and_then(|n| n.utf8_text(text.as_bytes()).ok())
                        .map(str::to_string);
                    child_container = impl_target;
                }
                "type_item" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::TypeAlias, container));
                    }
                    descend = false;
                }
                "const_item" | "static_item" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Constant, container));
                    }
                    descend = false;
                }
                "mod_item" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Module, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                _ => {}
            },

            LanguageHint::JavaScript | LanguageHint::TypeScript => match kind {
                "function_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Function, container));
                    }
                    descend = false;
                }
                "class_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Class, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                "interface_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Interface, container));
                    }
                    descend = false;
                }
                "type_alias_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::TypeAlias, container));
                    }
                    descend = false;
                }
                "enum_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Enum, container));
                    }
                    descend = false;
                }
                "method_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Method, container));
                    }
                    descend = false;
                }
                "variable_declarator" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        if name.kind() == "identifier" {
                            out.push(make_record(node, name, text, lines, path, SymbolKind::Variable, container));
                        }
                    }
                    descend = false;
                }
                _ => {}
            },

            LanguageHint::Python => match kind {
                "function_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let s_kind = if container.is_some() {
                            SymbolKind::Method
                        } else {
                            SymbolKind::Function
                        };
                        out.push(make_record(node, name, text, lines, path, s_kind, container));
                    }
                    descend = false;
                }
                "class_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Class, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                _ => {}
            },

            LanguageHint::Go => match kind {
                "function_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Function, container));
                    }
                    descend = false;
                }
                "method_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let receiver = node
                            .child_by_field_name("receiver")
                            .and_then(|r| r.utf8_text(text.as_bytes()).ok())
                            .map(str::to_string);
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Method, receiver));
                    }
                    descend = false;
                }
                "type_spec" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let type_node = node.child_by_field_name("type");
                        let s_kind = match type_node.map(|n| n.kind()) {
                            Some("struct_type") => SymbolKind::Struct,
                            Some("interface_type") => SymbolKind::Interface,
                            _ => SymbolKind::TypeAlias,
                        };
                        out.push(make_record(node, name, text, lines, path, s_kind, container));
                    }
                    descend = false;
                }
                _ => {}
            },

            LanguageHint::C | LanguageHint::Cpp => match kind {
                "function_definition" => {
                    if let Some(declarator) = node.child_by_field_name("declarator") {
                        let mut cur = declarator;
                        while let Some(inner) = cur.child_by_field_name("declarator") {
                            cur = inner;
                        }
                        out.push(make_record(node, cur, text, lines, path, SymbolKind::Function, container));
                    }
                    descend = false;
                }
                "class_specifier" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Class, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                "struct_specifier" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Struct, container));
                    }
                    descend = false;
                }
                "enum_specifier" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Enum, container));
                    }
                    descend = false;
                }
                "namespace_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Namespace, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                _ => {}
            },

            LanguageHint::Java => match kind {
                "class_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Class, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                "interface_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Interface, container));
                    }
                    descend = false;
                }
                "enum_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Enum, container));
                    }
                    descend = false;
                }
                "method_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Method, container));
                    }
                    descend = false;
                }
                "constructor_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Constructor, container));
                    }
                    descend = false;
                }
                _ => {}
            },

            LanguageHint::CSharp => match kind {
                "class_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Class, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                "interface_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Interface, container));
                    }
                    descend = false;
                }
                "struct_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Struct, container));
                    }
                    descend = false;
                }
                "enum_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Enum, container));
                    }
                    descend = false;
                }
                "method_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Method, container));
                    }
                    descend = false;
                }
                "property_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Property, container));
                    }
                    descend = false;
                }
                _ => {}
            },

            LanguageHint::Ruby => match kind {
                "method" | "singleton_method" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Method, container));
                    }
                    descend = false;
                }
                "class" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Class, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                "module" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Module, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                _ => {}
            },

            LanguageHint::Php => match kind {
                "function_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Function, container));
                    }
                    descend = false;
                }
                "method_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Method, container));
                    }
                    descend = false;
                }
                "class_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        let rec = make_record(node, name, text, lines, path, SymbolKind::Class, container);
                        child_container = Some(rec.name.clone());
                        out.push(rec);
                    }
                }
                "interface_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Interface, container));
                    }
                    descend = false;
                }
                _ => {}
            },

            LanguageHint::Shell => match kind {
                "function_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        out.push(make_record(node, name, text, lines, path, SymbolKind::Function, container));
                    }
                    descend = false;
                }
                _ => {}
            },

            LanguageHint::Sql => match kind {
                "create_table_statement" => {
                    let mut cursor = node.walk();
                    for child in node.children(&mut cursor) {
                        if child.kind() == "table_name" || child.kind() == "identifier" {
                            out.push(make_record(node, child, text, lines, path, SymbolKind::Struct, container));
                            break;
                        }
                    }
                    descend = false;
                }
                "create_view_statement" => {
                    let mut cursor = node.walk();
                    for child in node.children(&mut cursor) {
                        if child.kind() == "view_name" || child.kind() == "identifier" {
                            out.push(make_record(node, child, text, lines, path, SymbolKind::TypeAlias, container));
                            break;
                        }
                    }
                    descend = false;
                }
                "create_function_statement" => {
                    let mut cursor = node.walk();
                    for child in node.children(&mut cursor) {
                        if child.kind() == "function_name" || child.kind() == "identifier" {
                            out.push(make_record(node, child, text, lines, path, SymbolKind::Function, container));
                            break;
                        }
                    }
                    descend = false;
                }
                _ => {}
            },

            _ => {}
        }

        if descend {
            let mut cursor = node.walk();
            let children: Vec<Node> = node.children(&mut cursor).collect();
            for child in children.into_iter().rev() {
                let ck = child.kind();
                if ck == "comment" || ck == "string_literal" || ck == "number_literal" || ck == "raw_string_literal" {
                    continue;
                }
                stack.push((child, child_container.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_rust_symbols() {
        let code = r#"
pub struct User {
    id: u64,
}

pub enum Status {
    Active,
    Inactive,
}

impl User {
    pub fn get_id(&self) -> u64 {
        self.id
    }
}

pub fn create_user() -> User {
    User { id: 1 }
}
"#;
        let syms = extract_symbols(Path::new("user.rs"), code, LanguageHint::Rust);
        let names: Vec<(&str, SymbolKind)> = syms.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert!(names.contains(&("User", SymbolKind::Struct)));
        assert!(names.contains(&("Status", SymbolKind::Enum)));
        assert!(names.contains(&("Active", SymbolKind::EnumMember)));
        assert!(names.contains(&("get_id", SymbolKind::Method)));
        assert!(names.contains(&("create_user", SymbolKind::Function)));
    }

    #[test]
    fn extracts_typescript_symbols() {
        let code = r#"
export interface Item {
    name: string;
}

export class OrderService {
    process() {}
}

export function helper() {}
"#;
        let syms = extract_symbols(Path::new("app.ts"), code, LanguageHint::TypeScript);
        let names: Vec<(&str, SymbolKind)> = syms.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert!(names.contains(&("Item", SymbolKind::Interface)));
        assert!(names.contains(&("OrderService", SymbolKind::Class)));
        assert!(names.contains(&("process", SymbolKind::Method)));
        assert!(names.contains(&("helper", SymbolKind::Function)));
    }

    #[test]
    fn extracts_python_symbols() {
        let code = r#"
class Calculator:
    def add(self, a, b):
        return a + b

def main():
    pass
"#;
        let syms = extract_symbols(Path::new("calc.py"), code, LanguageHint::Python);
        let names: Vec<(&str, SymbolKind)> = syms.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert!(names.contains(&("Calculator", SymbolKind::Class)));
        assert!(names.contains(&("add", SymbolKind::Method)));
        assert!(names.contains(&("main", SymbolKind::Function)));
    }

    #[test]
    fn extracts_go_symbols() {
        let code = r#"
package main

type Config struct {
    Host string
}

func (c *Config) GetHost() string {
    return c.Host
}

func Run() {}
"#;
        let syms = extract_symbols(Path::new("main.go"), code, LanguageHint::Go);
        let names: Vec<(&str, SymbolKind)> = syms.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert!(names.contains(&("Config", SymbolKind::Struct)));
        assert!(names.contains(&("GetHost", SymbolKind::Method)));
        assert!(names.contains(&("Run", SymbolKind::Function)));
    }
}
