//! 服务器管理页面（F-22 ～ F-28）。

pub mod card;
pub mod form;
pub mod result;
pub mod view;

pub use form::{ServerForm, ServerFormEvent};
pub(crate) use view::ConfigImported;
pub use view::ServersView;
