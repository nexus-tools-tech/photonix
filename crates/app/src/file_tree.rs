//! Workspace file tree listing with simple hierarchy.



use std::collections::{BTreeMap, HashSet};

use std::path::{Path, PathBuf};



use photonix_workspace::Workspace;



#[derive(Debug, Clone)]

pub struct TreeEntry {

    pub depth: usize,

    pub path: PathBuf,

    pub name: String,

    pub is_dir: bool,

    pub has_children: bool,

}



/// One painted file-tree row. Built on data/collapse/filter changes, not per frame.

#[derive(Debug, Clone)]

pub struct VisibleTreeRow {

    pub depth: usize,

    pub path: PathBuf,

    pub name: String,

    pub is_dir: bool,

    pub expanded: bool,

    pub selected: bool,

}



pub fn list_workspace_files(ws: &Workspace) -> Vec<PathBuf> {

    if ws.root.is_file() {

        return vec![ws.root.clone()];

    }

    let ignore = ws.load_ignore();

    let roots: Vec<_> = ws.all_roots().map(Path::to_path_buf).collect();

    let root_refs: Vec<&Path> = roots.iter().map(|p| p.as_path()).collect();

    photonix_workspace::walk_workspace_roots(&root_refs, &ignore)

}



#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]

struct NodeKey {

    is_file: bool,

    name_lc: String,

    name: String,

}



struct TreeNode {

    name: String,

    path: PathBuf,

    is_dir: bool,

    children: BTreeMap<NodeKey, TreeNode>,

}



pub fn build_tree_entries(root: &Path, paths: &[PathBuf]) -> Vec<TreeEntry> {

    if root.is_file() || (paths.len() == 1 && paths[0] == root) {

        let name = root

            .file_name()

            .and_then(|n| n.to_str())

            .unwrap_or("File")

            .to_string();

        return vec![TreeEntry {

            depth: 0,

            path: root.to_path_buf(),

            name,

            is_dir: false,

            has_children: false,

        }];

    }



    let mut root_node = TreeNode {

        name: String::new(),

        path: root.to_path_buf(),

        is_dir: true,

        children: BTreeMap::new(),

    };



    for path in paths {

        let rel = match path.strip_prefix(root) {

            Ok(r) => r,

            Err(_) => path.as_path(),

        };

        let rel_str = rel.to_string_lossy().replace('\\', "/");

        let parts: Vec<&str> = rel_str

            .split('/')

            .filter(|p| !p.is_empty() && *p != ".")

            .collect();

        if parts.is_empty() {

            continue;

        }



        let mut current = &mut root_node;

        let mut current_path = root.to_path_buf();

        let num_parts = parts.len();



        for (depth, part) in parts.into_iter().enumerate() {

            let is_last = depth + 1 == num_parts;

            let is_dir = !is_last;

            current_path = current_path.join(part);



            let key = NodeKey {

                is_file: !is_dir,

                name_lc: part.to_lowercase(),

                name: part.to_string(),

            };



            current = current.children.entry(key).or_insert_with(|| TreeNode {

                name: part.to_string(),

                path: current_path.clone(),

                is_dir,

                children: BTreeMap::new(),

            });

            if is_dir {

                current.is_dir = true;

            }

        }

    }



    let mut entries = Vec::new();

    flatten_tree(&root_node, 0, &mut entries);

    entries

}



fn flatten_tree(node: &TreeNode, depth: usize, out: &mut Vec<TreeEntry>) {

    for child in node.children.values() {

        let has_children = !child.children.is_empty();

        let is_dir = child.is_dir || has_children;

        out.push(TreeEntry {

            depth,

            path: child.path.clone(),

            name: child.name.clone(),

            is_dir,

            has_children,

        });

        if is_dir {

            flatten_tree(child, depth + 1, out);

        }

    }

}



/// Case-insensitive name filter. Matching files keep ancestor directories;

/// matching directories keep their descendants.

#[cfg(test)]

pub fn filter_tree_entries(entries: &[TreeEntry], query: &str) -> Vec<TreeEntry> {

    let needle = query.trim();

    if needle.is_empty() {

        return entries.to_vec();

    }

    let keep = filter_keep_indices(entries, &needle.to_lowercase());

    entries

        .iter()

        .enumerate()

        .filter(|(i, _)| keep.contains(i))

        .map(|(_, e)| e.clone())

        .collect()

}



fn filter_keep_indices(entries: &[TreeEntry], needle_lc: &str) -> HashSet<usize> {

    let mut parent_of = vec![None; entries.len()];

    let mut depth_stack: Vec<(usize, usize)> = Vec::new(); // (depth, index)



    for (i, entry) in entries.iter().enumerate() {

        while let Some(&(d, _)) = depth_stack.last() {

            if d >= entry.depth {

                depth_stack.pop();

            } else {

                break;

            }

        }

        if let Some(&(_, parent_idx)) = depth_stack.last() {

            parent_of[i] = Some(parent_idx);

        }

        if entry.is_dir {

            depth_stack.push((entry.depth, i));

        }

    }



    let mut keep = HashSet::new();

    for (i, entry) in entries.iter().enumerate() {

        if !entry.name.to_lowercase().contains(needle_lc) {

            continue;

        }

        keep.insert(i);



        // Climb up parents

        let mut cur = parent_of[i];

        while let Some(p_idx) = cur {

            if !keep.insert(p_idx) {

                break; // Ancestor already visited

            }

            cur = parent_of[p_idx];

        }



        // If directory matched, include all descendants

        if entry.is_dir {

            let mut j = i + 1;

            while j < entries.len() && entries[j].depth > entry.depth {

                keep.insert(j);

                j += 1;

            }

        }

    }

    keep

}



/// Filter flat tree rows hidden under collapsed directory nodes.

#[cfg(test)]

pub fn visible_tree_entries(entries: &[TreeEntry], expanded: &HashSet<PathBuf>) -> Vec<TreeEntry> {

    build_visible_tree_rows(entries, expanded, "", None, None)

        .into_iter()

        .map(|row| TreeEntry {

            depth: row.depth,

            path: row.path,

            name: row.name,

            is_dir: row.is_dir,

            has_children: row.is_dir,

        })

        .collect()

}



/// Materialize only the rows the virtual list will paint.

///

/// Filter / collapse work happens here (on data change), never inside `Render`.

/// A workspace root row is the tree's expand/collapse handle for the whole folder.

pub fn build_visible_tree_rows(

    entries: &[TreeEntry],

    expanded_dirs: &HashSet<PathBuf>,

    filter_query: &str,

    active_path: Option<&Path>,

    workspace: Option<(&Path, &str)>,

) -> Vec<VisibleTreeRow> {

    let needle = filter_query.trim();

    let filtering = !needle.is_empty();

    let keep = if filtering {

        Some(filter_keep_indices(entries, &needle.to_lowercase()))

    } else {

        None

    };



    let mut out = Vec::new();

    // Do not show a workspace folder header if the workspace is a single file.

    let workspace = workspace.filter(|(root, _)| {

        !root.is_file() && !(entries.len() == 1 && !entries[0].is_dir && entries[0].path == *root)

    });

    let depth_off = usize::from(workspace.is_some());

    if let Some((root, name)) = workspace {

        let has_children = if let Some(keep) = &keep {

            !keep.is_empty()

        } else {

            !entries.is_empty()

        };

        let is_expanded = has_children && (filtering || expanded_dirs.contains(root));

        out.push(VisibleTreeRow {

            depth: 0,

            path: root.to_path_buf(),

            name: name.to_string(),

            is_dir: true,

            expanded: is_expanded,

            selected: false,

        });

        if !is_expanded {

            return out;

        }

    }



    if let Some(keep) = &keep {

        for (i, entry) in entries.iter().enumerate() {

            if !keep.contains(&i) {

                continue;

            }

            let is_expanded = if entry.is_dir {

                entry.has_children

            } else {

                false

            };

            out.push(VisibleTreeRow {

                depth: entry.depth + depth_off,

                path: entry.path.clone(),

                name: entry.name.clone(),

                is_dir: entry.is_dir,

                expanded: is_expanded,

                selected: active_path.is_some_and(|p| p == entry.path.as_path()),

            });

        }

    } else {

        let mut i = 0;

        while i < entries.len() {

            let entry = &entries[i];

            let is_expanded = if entry.is_dir {

                entry.has_children && expanded_dirs.contains(&entry.path)

            } else {

                false

            };

            out.push(VisibleTreeRow {

                depth: entry.depth + depth_off,

                path: entry.path.clone(),

                name: entry.name.clone(),

                is_dir: entry.is_dir,

                expanded: is_expanded,

                selected: active_path.is_some_and(|p| p == entry.path.as_path()),

            });

            i += 1;

            if entry.is_dir && !is_expanded {

                while i < entries.len() && entries[i].depth > entry.depth {

                    i += 1;

                }

            }

        }

    }

    out

}



pub fn relative_display(root: &Path, path: &Path) -> String {

    path.strip_prefix(root)

        .unwrap_or(path)

        .to_string_lossy()

        .replace('\\', "/")

}



/// Persist expanded directories as workspace-relative `/` paths.

pub fn expanded_paths_to_rel(root: &Path, expanded: &HashSet<PathBuf>) -> Vec<String> {

    let mut rels: Vec<String> = expanded

        .iter()

        .map(|p| relative_display(root, p))

        .collect();

    rels.sort();

    rels

}



/// Restore expanded directories from workspace-relative paths.

pub fn expanded_paths_from_rel(root: &Path, rels: &[String]) -> HashSet<PathBuf> {

    rels.iter()

        .map(|rel| {

            let mut p = root.to_path_buf();

            for part in rel.split(['/', '\\']) {

                if !part.is_empty() && part != "." {

                    p.push(part);

                }

            }

            p

        })

        .collect()

}



#[allow(unused_imports)]

pub use expanded_paths_from_rel as collapsed_paths_from_rel;

#[allow(unused_imports)]

pub use expanded_paths_to_rel as collapsed_paths_to_rel;



/// Whether a directory row has visible children (uses full flat list + collapse state).

#[cfg(test)]

pub fn directory_expanded_for_path(

    entries: &[TreeEntry],

    path: &Path,

    expanded: &HashSet<PathBuf>,

) -> bool {

    if !expanded.contains(path) {

        return false;

    }

    let Some((idx, entry)) = entries

        .iter()

        .enumerate()

        .find(|(_, e)| e.path == path && e.is_dir)

    else {

        return false;

    };

    entry.has_children

        || entries

            .get(idx + 1)

            .is_some_and(|next| next.depth > entry.depth)

}



#[cfg(test)]

mod tests {

    use super::*;

    use std::collections::HashSet;



    #[test]

    fn tree_includes_directories() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("docs/readme.md")];

        let entries = build_tree_entries(&root, &paths);

        assert!(entries.iter().any(|e| e.name == "src" && e.depth == 0));

        assert!(entries.iter().any(|e| e.name == "main.rs"));

    }



    #[test]

    fn folders_sorted_before_files_alphabetically() {

        let root = PathBuf::from("/proj");

        let paths = vec![

            root.join("z_file.txt"),

            root.join("a_file.txt"),

            root.join("z_dir/sub.txt"),

            root.join("a_dir/sub.txt"),

            root.join("m_dir/sub.txt"),

            root.join("m_file.txt"),

        ];

        let entries = build_tree_entries(&root, &paths);

        let top_level: Vec<(&str, bool)> = entries

            .iter()

            .filter(|e| e.depth == 0)

            .map(|e| (e.name.as_str(), e.is_dir))

            .collect();

        assert_eq!(

            top_level,

            vec![

                ("a_dir", true),

                ("m_dir", true),

                ("z_dir", true),

                ("a_file.txt", false),

                ("m_file.txt", false),

                ("z_file.txt", false),

            ]

        );

    }



    #[test]

    fn directory_expanded_when_child_follows() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("docs/readme.md")];

        let entries = build_tree_entries(&root, &paths);

        let expanded = HashSet::from([root.join("src")]);

        assert!(directory_expanded_for_path(

            &entries,

            &root.join("src"),

            &expanded

        ));

        let main_idx = entries.iter().position(|e| e.name == "main.rs").unwrap();

        assert!(!directory_expanded_for_path(

            &entries,

            &entries[main_idx].path,

            &expanded

        ));

    }



    #[test]

    fn collapsed_directory_hides_descendants() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("docs/readme.md")];

        let entries = build_tree_entries(&root, &paths);

        // By default, src is not in expanded, so it is collapsed

        let expanded = HashSet::new();

        let visible = visible_tree_entries(&entries, &expanded);

        assert!(visible.iter().any(|e| e.name == "src"));

        assert!(!visible.iter().any(|e| e.name == "main.rs"));

    }



    #[test]

    fn expanded_rel_paths_round_trip() {

        let root = PathBuf::from("/proj");

        let src = root.join("src");

        let nested = root.join("src").join("lib");

        let set = HashSet::from([src.clone(), nested.clone()]);

        let rels = expanded_paths_to_rel(&root, &set);

        assert!(rels.contains(&"src".to_string()));

        assert!(rels

            .iter()

            .any(|r| r == "src/lib" || r.ends_with("src/lib")));

        let restored = expanded_paths_from_rel(&root, &rels);

        assert!(restored.contains(&src));

        assert!(restored.contains(&nested));

    }



    #[test]

    fn filter_keeps_ancestors_of_matching_file() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("docs/readme.md")];

        let entries = build_tree_entries(&root, &paths);

        let filtered = filter_tree_entries(&entries, "MAIN");

        assert!(filtered.iter().any(|e| e.name == "src" && e.is_dir));

        assert!(filtered.iter().any(|e| e.name == "main.rs"));

        assert!(!filtered.iter().any(|e| e.name == "docs"));

        assert!(!filtered.iter().any(|e| e.name == "readme.md"));

    }



    #[test]

    fn filter_directory_keeps_descendants() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("docs/readme.md")];

        let entries = build_tree_entries(&root, &paths);

        let filtered = filter_tree_entries(&entries, "src");

        assert!(filtered.iter().any(|e| e.name == "src"));

        assert!(filtered.iter().any(|e| e.name == "main.rs"));

        assert!(!filtered.iter().any(|e| e.name == "readme.md"));

    }



    #[test]

    fn empty_filter_returns_all() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs")];

        let entries = build_tree_entries(&root, &paths);

        assert_eq!(filter_tree_entries(&entries, "  ").len(), entries.len());

    }



    #[test]

    fn workspace_root_row_collapses_all_children() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("readme.md")];

        let entries = build_tree_entries(&root, &paths);

        // If workspace root is not in expanded_dirs, it is collapsed

        let expanded = HashSet::new();

        let rows = build_visible_tree_rows(

            &entries,

            &expanded,

            "",

            None,

            Some((root.as_path(), "proj")),

        );

        assert_eq!(rows.len(), 1);

        assert_eq!(rows[0].name, "proj");

        assert!(rows[0].is_dir);

        assert!(!rows[0].expanded);

    }



    #[test]

    fn workspace_root_expanded_shows_children_with_depth_offset() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs")];

        let entries = build_tree_entries(&root, &paths);

        // Root is expanded, src is expanded

        let expanded = HashSet::from([root.clone(), root.join("src")]);

        let rows = build_visible_tree_rows(

            &entries,

            &expanded,

            "",

            Some(paths[0].as_path()),

            Some((root.as_path(), "proj")),

        );

        assert!(rows[0].expanded);

        assert_eq!(rows[0].depth, 0);

        let src = rows.iter().find(|r| r.name == "src").expect("src dir");

        assert_eq!(src.depth, 1);

        assert!(src.is_dir && src.expanded);

        let main = rows.iter().find(|r| r.name == "main.rs").expect("main.rs");

        assert_eq!(main.depth, 2);

        assert!(main.selected);

        assert!(!main.is_dir);

    }



    #[test]

    fn filter_ignores_collapse_so_matches_stay_visible() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("docs/readme.md")];

        let entries = build_tree_entries(&root, &paths);

        // Even when expanded is empty, filter shows matches

        let expanded = HashSet::new();

        let rows = build_visible_tree_rows(

            &entries,

            &expanded,

            "MAIN",

            None,

            Some((root.as_path(), "proj")),

        );

        assert!(rows.iter().any(|r| r.name == "proj" && r.expanded));

        assert!(rows.iter().any(|r| r.name == "src" && r.is_dir));

        assert!(rows.iter().any(|r| r.name == "main.rs"));

        assert!(!rows.iter().any(|r| r.name == "readme.md"));

    }



    #[test]

    fn nested_dir_collapse_hides_only_descendants() {

        let root = PathBuf::from("/proj");

        let paths = vec![root.join("src/main.rs"), root.join("docs/readme.md")];

        let entries = build_tree_entries(&root, &paths);

        // Root is expanded, docs is expanded, src is NOT expanded

        let expanded = HashSet::from([root.clone(), root.join("docs")]);

        let rows = build_visible_tree_rows(

            &entries,

            &expanded,

            "",

            None,

            Some((root.as_path(), "proj")),

        );

        assert!(rows.iter().any(|r| r.name == "src" && !r.expanded));

        assert!(!rows.iter().any(|r| r.name == "main.rs"));

        assert!(rows.iter().any(|r| r.name == "readme.md"));

    }



    #[test]

    fn single_file_workspace_shows_only_single_file_row() {

        let file = PathBuf::from("/proj/将领排名.md");

        let entries = build_tree_entries(&file, &[file.clone()]);

        assert_eq!(entries.len(), 1);

        assert!(!entries[0].is_dir);

        assert_eq!(entries[0].name, "将领排名.md");



        let expanded = HashSet::from([file.clone()]);

        let rows = build_visible_tree_rows(

            &entries,

            &expanded,

            "",

            Some(&file),

            Some((file.as_path(), "将领排名.md")),

        );

        assert_eq!(rows.len(), 1);

        assert_eq!(rows[0].depth, 0);

        assert_eq!(rows[0].name, "将领排名.md");

        assert!(!rows[0].is_dir);

        assert!(rows[0].selected);

    }



    #[test]

    fn default_opened_workspace_collapses_all_descendant_folders() {

        let root = PathBuf::from("/proj");

        let paths = vec![

            root.join("src/main.rs"),

            root.join("src/util/helper.rs"),

            root.join("docs/readme.md"),

            root.join("Cargo.toml"),

        ];

        let entries = build_tree_entries(&root, &paths);

        // When a workspace folder is opened, only the workspace root is expanded by default.

        let expanded = HashSet::from([root.clone()]);

        let rows = build_visible_tree_rows(

            &entries,

            &expanded,

            "",

            None,

            Some((root.as_path(), "proj")),

        );

        // Row 0: Workspace root "proj" (expanded)

        assert_eq!(rows[0].name, "proj");

        assert!(rows[0].is_dir);

        assert!(rows[0].expanded);

        assert_eq!(rows[0].depth, 0);



        // Direct children under root:

        let src = rows.iter().find(|r| r.name == "src").expect("src row");

        assert!(src.is_dir);

        assert!(!src.expanded); // COLLAPSED!

        assert_eq!(src.depth, 1);



        let docs = rows.iter().find(|r| r.name == "docs").expect("docs row");

        assert!(docs.is_dir);

        assert!(!docs.expanded); // COLLAPSED!

        assert_eq!(docs.depth, 1);



        let cargo = rows.iter().find(|r| r.name == "Cargo.toml").expect("Cargo.toml row");

        assert!(!cargo.is_dir);

        assert_eq!(cargo.depth, 1);



        // Descendants inside src and docs MUST NOT be visible!

        assert!(!rows.iter().any(|r| r.name == "main.rs"));

        assert!(!rows.iter().any(|r| r.name == "helper.rs"));

        assert!(!rows.iter().any(|r| r.name == "readme.md"));

        assert!(!rows.iter().any(|r| r.name == "util"));

    }



    #[test]

    fn expanding_descendant_folder_shows_its_immediate_children() {

        let root = PathBuf::from("/proj");

        let paths = vec![

            root.join("src/main.rs"),

            root.join("src/util/helper.rs"),

            root.join("Cargo.toml"),

        ];

        let entries = build_tree_entries(&root, &paths);

        // User expands "src"

        let expanded = HashSet::from([root.clone(), root.join("src")]);

        let rows = build_visible_tree_rows(

            &entries,

            &expanded,

            "",

            None,

            Some((root.as_path(), "proj")),

        );

        let src = rows.iter().find(|r| r.name == "src").expect("src row");

        assert!(src.expanded);



        // main.rs is visible at depth 2

        let main = rows.iter().find(|r| r.name == "main.rs").expect("main.rs row");

        assert_eq!(main.depth, 2);



        // util is visible at depth 2, but collapsed!

        let util = rows.iter().find(|r| r.name == "util").expect("util row");

        assert_eq!(util.depth, 2);

        assert!(util.is_dir);

        assert!(!util.expanded);



        // helper.rs inside util is STILL hidden!

        assert!(!rows.iter().any(|r| r.name == "helper.rs"));

    }



    #[test]

    fn instant_filter_with_many_items() {

        let root = PathBuf::from("/proj");

        let mut paths = Vec::new();

        for i in 0..1000 {

            paths.push(root.join(format!("dir_{}/nested_{}/file_{}.txt", i / 10, i % 10, i)));

        }

        let entries = build_tree_entries(&root, &paths);

        let start = std::time::Instant::now();

        let filtered = filter_tree_entries(&entries, "file_500");

        let elapsed = start.elapsed();

        assert!(elapsed.as_millis() < 50, "filtering took too long: {:?}", elapsed);

        assert!(filtered.iter().any(|e| e.name == "file_500.txt"));

    }

}

