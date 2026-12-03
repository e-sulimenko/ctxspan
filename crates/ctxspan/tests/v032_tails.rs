use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ctxspan_config::{default_config_path, Config};
use ctxspan_core::{indexer, GraphStore, IndexOptions};
use ctxspan_extract_graphql::GraphqlExtractor;
use ctxspan_extract_nestjs::NestJsRoutesExtractor;
use ctxspan_extract_react::ReactComponentsExtractor;
use ctxspan_extract_ts::{HttpClientExtractor, TypeScriptExtractor};

fn temp_repo() -> PathBuf {
  let path = std::env::temp_dir().join(format!(
    "ctxspan-v032-tails-{}-{}",
    std::process::id(),
    SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap()
      .as_nanos()
  ));
  let _ = fs::remove_dir_all(&path);
  fs::create_dir_all(&path).unwrap();
  path
}

fn write(path: &Path, content: &str) {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).unwrap();
  }
  fs::write(path, content).unwrap();
}

fn index_and_open(root: &Path) -> GraphStore {
  Config::template()
    .write(&default_config_path(root))
    .unwrap();
  let config_path = default_config_path(root);
  let config = Config::load(&config_path).unwrap();
  let repo_root = config.repo_root(&config_path).unwrap();
  let graph_path = config.graph_db_path(&config_path);
  let plan = indexer::plan(&repo_root, &config.ignore).unwrap();
  indexer::run(
    &plan,
    &[
      &TypeScriptExtractor,
      &NestJsRoutesExtractor,
      &GraphqlExtractor,
      &ReactComponentsExtractor,
      &HttpClientExtractor,
    ],
    &graph_path,
    IndexOptions::default(),
  )
  .unwrap();
  GraphStore::open(&graph_path).unwrap()
}

#[test]
fn nest_workspace_enum_apipath_emits_route() {
  let root = temp_repo();
  write(
    &root.join("packages/shared/src/ApiPath.ts"),
    "export enum ApiPath {\n  Webhooks = 'webhooks',\n  Emailing = 'emailing',\n}\n",
  );
  write(
    &root.join("src/unsubscribe.controller.ts"),
    r#"
import { Controller, Post } from '@nestjs/common';
import { ApiPath } from 'twenty-shared/types';

@Controller(`${ApiPath.Emailing}/unsubscribe`)
export class UnsubscribeController {
  @Post()
  handle() {}
}
"#,
  );

  let store = index_and_open(&root);
  assert!(store
    .get_node("route:POST /emailing/unsubscribe")
    .unwrap()
    .is_some());
  let handles = store
    .edges_out("route:POST /emailing/unsubscribe", "HANDLES")
    .unwrap();
  assert!(handles.iter().any(|(edge, _)| {
    edge.dst == "fn:src/unsubscribe.controller.ts#UnsubscribeController.handle"
  }));
  assert!(store.get_node("route:POST /").unwrap().is_none());
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn orval_component_calls_route() {
  let root = temp_repo();
  write(
    &root.join("src/app.controller.ts"),
    r#"
import { Controller, Get } from '@nestjs/common';

@Controller('api/broadcasts')
export class BroadcastsController {
  @Get('active')
  getActiveBroadcast() {}
}
"#,
  );
  write(
    &root.join("src/api.ts"),
    r#"
export function getActiveBroadcast(params, signal) {
  return apiClient({ url: `/api/broadcasts/active`, method: 'GET', params, signal });
}
export function getGetActiveBroadcastQueryOptions(params) {
  const queryFn = ({ signal }) => getActiveBroadcast(params, signal);
  return { queryFn };
}
export function useGetActiveBroadcast(params) {
  const queryOptions = getGetActiveBroadcastQueryOptions(params);
  return useQuery(queryOptions);
}
"#,
  );
  write(
    &root.join("src/Page.tsx"),
    r#"
export function Page() {
  useGetActiveBroadcast({ modelId: '1' });
  return <div />;
}
"#,
  );

  let store = index_and_open(&root);
  let calls = store
    .edges_out("component:src/Page.tsx#Page", "CALLS")
    .unwrap();
  assert!(
    calls
      .iter()
      .any(|(edge, _)| edge.dst == "route:GET /api/broadcasts/active"),
    "component should CALL orval route, got {calls:?}"
  );
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn gql_use_query_calls_seed_operation() {
  let root = temp_repo();
  write(
    &root.join("src/user.resolver.ts"),
    r#"
import { Query, Resolver } from '@nestjs/graphql';

@Resolver()
export class UserResolver {
  @Query()
  currentUser() { return null; }
}
"#,
  );
  write(
    &root.join("src/UserBadge.tsx"),
    r#"
import { gql, useQuery } from '@apollo/client';

const GET = gql`
  query GetCurrentUser {
    currentUser { id }
  }
`;

export function UserBadge() {
  useQuery(GET);
  return <span />;
}
"#,
  );

  let store = index_and_open(&root);
  let calls = store
    .edges_out("component:src/UserBadge.tsx#UserBadge", "CALLS")
    .unwrap();
  assert!(
    calls
      .iter()
      .any(|(edge, _)| edge.dst == "gql:Query.currentUser"),
    "component should CALL gql:Query.currentUser, got {calls:?}"
  );
  let _ = fs::remove_dir_all(&root);
}
