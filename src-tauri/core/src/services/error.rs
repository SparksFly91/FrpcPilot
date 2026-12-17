#[derive(Debug)]
pub enum OperationError {
    InvalidInput(String),
    NotFound,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for OperationError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}
