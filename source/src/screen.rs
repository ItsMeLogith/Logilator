pub mod dashboard;
pub mod journal;
pub mod logic_ai;
pub mod page;
pub mod sidebar;
pub mod tickers_table;

#[derive(thiserror::Error, Debug, Clone)]
pub enum DashboardError {
    #[error("Fetch error: {0}")]
    Fetch(String, Option<uuid::Uuid>),
    #[error("Pane set error: {0}")]
    PaneSet(String),
    #[error("Unknown error: {0}")]
    Unknown(String),
}
