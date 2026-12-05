mod dotenv;
mod ids;
mod rust_patterns;
mod ts_parse;
mod ts_patterns;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use ctxspan_core::{Edge, ExtractContext, ExtractResult, Extractor, Node};

use crate::dotenv::parse_env_example;
use crate::ids::{env_id, file_id};
use crate::rust_patterns::collect_rust_env_reads;
use crate::ts_parse::{is_env_example_file, is_rust_file, is_ts_file, parse_source};
use crate::ts_patterns::{collect_ts_config_reads, collect_ts_env_reads, ConfigEnv};

const NODE_CONFIG_ENV_FILE: &str = "config/custom-environment-variables.json";

pub const CONFIDENCE: f32 = 0.95;

#[derive(Debug, Default, Clone, Copy)]
pub struct EnvVarsExtractor;

impl Extractor for EnvVarsExtractor {
  fn name(&self) -> &str {
    "env-vars"
  }

  fn files_of_interest(&self, files: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    files
      .iter()
      .filter(|path| is_ts_file(path) || is_rust_file(path) || is_env_example_file(path))
      .cloned()
      .collect()
  }

  fn per_file_independent(&self) -> bool {
    true
  }

  fn extract(&self, ctx: &ExtractContext) -> Result<ExtractResult> {
    let repo_root = ctx
      .repo_root
      .canonicalize()
      .unwrap_or_else(|_| ctx.repo_root.clone());

    let seed_fns: Vec<Node> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "fn")
      .cloned()
      .collect();
    let known_fn_ids: HashSet<String> = seed_fns.iter().map(|n| n.id.clone()).collect();
    let known_mod_file_ids: HashSet<String> = ctx
      .seed_nodes
      .iter()
      .filter(|n| n.kind == "mod" || n.kind == "file")
      .map(|n| n.id.clone())
      .collect();

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let (config_envs, config_file) = load_node_config_envs(&repo_root);

    for relative in &ctx.files {
      let absolute = repo_root.join(relative);
      let file_path = relative.to_string_lossy().replace('\\', "/");

      if is_env_example_file(relative) {
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        extract_env_example(&file_path, &source, &mut nodes, &mut edges);
        continue;
      }

      if is_ts_file(relative) {
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        let tree = parse_source(&source, &file_path)?;
        collect_ts_env_reads(
          tree.root_node(),
          &source,
          &file_path,
          &known_fn_ids,
          &known_mod_file_ids,
          &mut nodes,
          &mut edges,
        );
        collect_ts_config_reads(
          tree.root_node(),
          &source,
          &file_path,
          &known_fn_ids,
          &known_mod_file_ids,
          &config_envs,
          config_file.as_deref(),
          &mut nodes,
          &mut edges,
        );
        continue;
      }

      if is_rust_file(relative) {
        let source =
          fs::read_to_string(&absolute).with_context(|| format!("read {}", absolute.display()))?;
        collect_rust_env_reads(&source, &file_path, &seed_fns, &mut nodes, &mut edges)?;
      }
    }

    Ok(ExtractResult { nodes, edges })
  }
}

/// `config/custom-environment-variables.json` maps config paths to env names.
/// `config.get('clickhouse.host')` then reads `CLICKHOUSE_HOST`.
fn load_node_config_envs(repo_root: &Path) -> (HashMap<String, ConfigEnv>, Option<String>) {
  let absolute = repo_root.join(NODE_CONFIG_ENV_FILE);
  let Ok(source) = fs::read_to_string(&absolute) else {
    return (HashMap::new(), None);
  };
  let Ok(value) = serde_json::from_str::<serde_json::Value>(&source) else {
    return (HashMap::new(), None);
  };
  let mut out = HashMap::new();
  flatten_config_envs(&value, "", &source, &mut out);
  (out, Some(NODE_CONFIG_ENV_FILE.to_owned()))
}

fn flatten_config_envs(
  value: &serde_json::Value,
  prefix: &str,
  source: &str,
  out: &mut HashMap<String, ConfigEnv>,
) {
  if let Some(text) = value.as_str() {
    if !prefix.is_empty() {
      out.insert(
        prefix.to_owned(),
        ConfigEnv {
          env: text.to_owned(),
          line: env_name_line(source, text),
        },
      );
    }
    return;
  }
  let Some(object) = value.as_object() else {
    return;
  };
  if let Some(name) = object.get("__name").and_then(|v| v.as_str()) {
    if !prefix.is_empty() {
      out.insert(
        prefix.to_owned(),
        ConfigEnv {
          env: name.to_owned(),
          line: env_name_line(source, name),
        },
      );
    }
    return;
  }
  for (key, child) in object {
    let next = if prefix.is_empty() {
      key.clone()
    } else {
      format!("{prefix}.{key}")
    };
    flatten_config_envs(child, &next, source, out);
  }
}

fn env_name_line(source: &str, name: &str) -> u32 {
  source
    .lines()
    .position(|line| line.contains(name))
    .map(|index| index as u32 + 1)
    .unwrap_or(1)
}

fn extract_env_example(
  file_path: &str,
  source: &str,
  nodes: &mut Vec<Node>,
  edges: &mut Vec<Edge>,
) {
  let file_node_id = file_id(file_path);
  if !nodes.iter().any(|n| n.id == file_node_id) {
    nodes.push(Node {
      id: file_node_id.clone(),
      kind: "file".to_owned(),
      name: Some(".env.example".to_owned()),
      path: Some(file_path.to_owned()),

      line: None,
    });
  }

  for key in parse_env_example(source) {
    let env_node_id = env_id(&key);
    if !nodes.iter().any(|n| n.id == env_node_id) {
      nodes.push(Node {
        id: env_node_id.clone(),
        kind: "env".to_owned(),
        name: Some(key.clone()),
        path: Some(file_path.to_owned()),

        line: None,
      });
    }
    if !edges
      .iter()
      .any(|e| e.src == file_node_id && e.dst == env_node_id && e.kind == "DOCUMENTS")
    {
      edges.push(Edge::new(
        file_node_id.clone(),
        env_node_id,
        "DOCUMENTS",
        CONFIDENCE,
      ));
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn extract_with_seed(files: &[(&str, &str)], seed: &[Node]) -> ExtractResult {
    let tmp = std::env::temp_dir().join(format!(
      "ctxspan-env-extract-{}-{}",
      std::process::id(),
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    for (rel, content) in files {
      let path = tmp.join(rel);
      if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
      }
      std::fs::write(path, content).unwrap();
    }

    let ctx = ExtractContext::with_seed(
      &tmp,
      files.iter().map(|(rel, _)| PathBuf::from(*rel)).collect(),
      seed.to_vec(),
      Vec::new(),
    );
    let result = EnvVarsExtractor.extract(&ctx).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    result
  }

  #[test]
  fn process_env_reads_with_seed_fn() {
    let seed = vec![Node {
      id: "fn:src/config/auth.ts#verifyToken".to_owned(),
      kind: "fn".to_owned(),
      name: Some("verifyToken".to_owned()),
      path: Some("src/config/auth.ts".to_owned()),

      line: None,
    }];
    let result = extract_with_seed(
      &[(
        "src/config/auth.ts",
        "export function verifyToken() { return process.env.JWT_SECRET; }",
      )],
      &seed,
    );
    assert!(result.nodes.iter().any(|n| n.id == "env:JWT_SECRET"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/config/auth.ts#verifyToken" && e.dst == "env:JWT_SECRET"
    }));
  }

  #[test]
  fn node_config_custom_environment_variables() {
    let seed = vec![
      Node {
        id: "fn:src/config.ts#connect".to_owned(),
        kind: "fn".to_owned(),
        name: Some("connect".to_owned()),
        path: Some("src/config.ts".to_owned()),
        line: None,
      },
      Node {
        id: "fn:src/config.ts#port".to_owned(),
        kind: "fn".to_owned(),
        name: Some("port".to_owned()),
        path: Some("src/config.ts".to_owned()),
        line: None,
      },
    ];
    let result = extract_with_seed(
      &[
        (
          "config/custom-environment-variables.json",
          "{\n  \"clickhouse\": {\n    \"host\": \"CLICKHOUSE_HOST\",\n    \"port\": {\"__name\": \"CLICKHOUSE_PORT\", \"__format\": \"number\"}\n  }\n}\n",
        ),
        (
          "src/config.ts",
          "const config = require('config');\nexport function connect() { return config.get('clickhouse.host'); }\nexport function port() { return config.get('clickhouse.port'); }\n",
        ),
      ],
      &seed,
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/config.ts#connect" && e.dst == "env:CLICKHOUSE_HOST"
    }));
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/config.ts#port" && e.dst == "env:CLICKHOUSE_PORT"
    }));
    let env = result
      .nodes
      .iter()
      .find(|n| n.id == "env:CLICKHOUSE_HOST")
      .expect("env node");
    assert_eq!(
      env.path.as_deref(),
      Some("config/custom-environment-variables.json")
    );
  }

  #[test]
  fn process_env_module_reads_mod_seed() {
    let seed = vec![Node {
      id: "mod:src/logger".to_owned(),
      kind: "mod".to_owned(),
      name: Some("logger".to_owned()),
      path: Some("src/logger.ts".to_owned()),

      line: None,
    }];
    let result = extract_with_seed(
      &[(
        "src/logger.ts",
        "const level = process.env.LOG_LEVEL || 'debug'\n",
      )],
      &seed,
    );
    assert!(result.nodes.iter().any(|n| n.id == "env:LOG_LEVEL"));
    assert!(result
      .edges
      .iter()
      .any(|e| { e.kind == "READS" && e.src == "mod:src/logger" && e.dst == "env:LOG_LEVEL" }));
  }

  #[test]
  fn process_env_class_method_uses_qualified_seed() {
    let seed = vec![Node {
      id: "fn:src/db/schema.ts#Schema.handle".to_owned(),
      kind: "fn".to_owned(),
      name: Some("Schema.handle".to_owned()),
      path: Some("src/db/schema.ts".to_owned()),

      line: None,
    }];
    let result = extract_with_seed(
      &[(
        "src/db/schema.ts",
        r#"
class Schema {
  public static async handle() {
    return process.env.NODE_ENV === 'production'
  }
}
export default Schema
"#,
      )],
      &seed,
    );
    assert!(result.edges.iter().any(|e| {
      e.kind == "READS" && e.src == "fn:src/db/schema.ts#Schema.handle" && e.dst == "env:NODE_ENV"
    }));
    assert!(!result
      .edges
      .iter()
      .any(|e| e.src == "fn:src/db/schema.ts#handle"));
  }

  #[test]
  fn process_env_constructor_does_not_fallback_to_mod() {
    let seed = vec![Node {
      id: "mod:src/cfg".to_owned(),
      kind: "mod".to_owned(),
      name: Some("cfg".to_owned()),
      path: Some("src/cfg.ts".to_owned()),

      line: None,
    }];
    let result = extract_with_seed(
      &[(
        "src/cfg.ts",
        "class Cfg { constructor() { this.x = process.env.SECRET } }\n",
      )],
      &seed,
    );
    assert!(result.edges.is_empty());
  }

  #[test]
  fn process_env_module_without_mod_seed_skips() {
    let result = extract_with_seed(
      &[(
        "src/logger.ts",
        "const level = process.env.LOG_LEVEL || 'debug'\n",
      )],
      &[],
    );
    assert!(result.edges.is_empty());
    assert!(result.nodes.is_empty());
  }

  #[test]
  fn env_example_documents() {
    let result = extract_with_seed(&[(".env.example", "JWT_SECRET=changeme\n")], &[]);
    assert!(result.nodes.iter().any(|n| n.id == "file:.env.example"));
    assert!(result.nodes.iter().any(|n| n.id == "env:JWT_SECRET"));
    assert!(result.edges.iter().any(|e| {
      e.kind == "DOCUMENTS" && e.src == "file:.env.example" && e.dst == "env:JWT_SECRET"
    }));
  }
}
