//! Behavioural tests for the managed browser download service.
//!
//! All network traffic stays on 127.0.0.1 against the scripted origin in
//! `support`; a fake local proxy is another `TestServer`. No external host is
//! contacted. Per-file parser/plan/publish/journal unit tests are loaded from
//! the production modules via `#[path]`.

mod choices;
mod classify;
mod engine;
mod engine_flow;
mod flow;
mod identity;
mod lifecycle;
mod offers_flow;
mod publish_flow;
mod quota_flow;
mod reservations;
mod restart_hint;
mod restore_flow;
mod resume;
mod route;
mod support;
