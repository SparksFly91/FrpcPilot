use sqlx::SqlitePool;

use crate::models::{Server, ServerPayload};
use crate::services::error::OperationError;

const SELECT_ALL: &str = "SELECT id, name, addr, port, token, protocol, tls_enable, remark, sort, pinned, enabled, created_at, updated_at FROM servers ORDER BY pinned DESC, sort ASC, id ASC";
const SELECT_BY_ID: &str = "SELECT id, name, addr, port, token, protocol, tls_enable, remark, sort, pinned, enabled, created_at, updated_at FROM servers WHERE id = ?";
const PROTOCOLS: [&str; 4] = ["tcp", "kcp", "quic", "websocket"];

pub async fn list(pool: &SqlitePool) -> Result<Vec<Server>, sqlx::Error> {
    sqlx::query_as::<_, Server>(SELECT_ALL)
        .fetch_all(pool)
        .await
}

pub async fn find(pool: &SqlitePool, id: i64) -> Result<Option<Server>, sqlx::Error> {
    sqlx::query_as::<_, Server>(SELECT_BY_ID)
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn create(pool: &SqlitePool, payload: &ServerPayload) -> Result<Server, OperationError> {
    validate(payload)?;

    let mut transaction = pool.begin().await?;
    let result = sqlx::query(
        "INSERT INTO servers (name, addr, port, token, protocol, tls_enable, remark, sort, pinned, enabled) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(payload.name.trim())
    .bind(payload.addr.trim())
    .bind(payload.port)
    .bind(clean(&payload.token))
    .bind(normalize_protocol(&payload.protocol))
    .bind(payload.tls_enable)
    .bind(clean(&payload.remark))
    .bind(payload.sort)
    .bind(payload.pinned)
    .bind(payload.enabled)
    .execute(&mut *transaction)
    .await?;

    let id = result.last_insert_rowid();
    if payload.enabled {
        disable_others(&mut *transaction, id).await?;
    }

    transaction.commit().await?;
    find(pool, id).await?.ok_or(OperationError::NotFound)
}

pub async fn update(pool: &SqlitePool, payload: &ServerPayload) -> Result<Server, OperationError> {
    let id = payload
        .id
        .ok_or_else(|| OperationError::InvalidInput("缺少服务器 ID".into()))?;
    validate(payload)?;

    let mut transaction = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE servers SET name = ?, addr = ?, port = ?, token = ?, protocol = ?, tls_enable = ?, \
         remark = ?, sort = ?, pinned = ?, enabled = ?, updated_at = datetime('now', 'localtime') \
         WHERE id = ?",
    )
    .bind(payload.name.trim())
    .bind(payload.addr.trim())
    .bind(payload.port)
    .bind(clean(&payload.token))
    .bind(normalize_protocol(&payload.protocol))
    .bind(payload.tls_enable)
    .bind(clean(&payload.remark))
    .bind(payload.sort)
    .bind(payload.pinned)
    .bind(payload.enabled)
    .bind(id)
    .execute(&mut *transaction)
    .await?;

    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    if payload.enabled {
        disable_others(&mut *transaction, id).await?;
    }

    transaction.commit().await?;
    find(pool, id).await?.ok_or(OperationError::NotFound)
}

pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), OperationError> {
    let result = sqlx::query("DELETE FROM servers WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    Ok(())
}

pub async fn set_enabled(
    pool: &SqlitePool,
    id: i64,
    enabled: bool,
) -> Result<Server, OperationError> {
    let mut transaction = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE servers SET enabled = ?, updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(enabled)
    .bind(id)
    .execute(&mut *transaction)
    .await?;

    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    if enabled {
        disable_others(&mut *transaction, id).await?;
    }

    transaction.commit().await?;
    find(pool, id).await?.ok_or(OperationError::NotFound)
}

pub async fn set_pinned(
    pool: &SqlitePool,
    id: i64,
    pinned: bool,
) -> Result<Server, OperationError> {
    let result = sqlx::query(
        "UPDATE servers SET pinned = ?, updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(pinned)
    .bind(id)
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    find(pool, id).await?.ok_or(OperationError::NotFound)
}

fn validate(payload: &ServerPayload) -> Result<(), OperationError> {
    if payload.name.trim().is_empty() {
        return Err(OperationError::InvalidInput("服务器名称不能为空".into()));
    }
    if payload.addr.trim().is_empty() {
        return Err(OperationError::InvalidInput("服务器地址不能为空".into()));
    }
    if !(1..=65535).contains(&payload.port) {
        return Err(OperationError::InvalidInput(
            "端口号必须在 1 - 65535 之间".into(),
        ));
    }
    Ok(())
}

fn normalize_protocol(raw: &str) -> String {
    let value = raw.trim().to_ascii_lowercase();
    if PROTOCOLS.contains(&value.as_str()) {
        value
    } else {
        "tcp".into()
    }
}

fn clean(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

async fn disable_others<'e, E>(executor: E, id: i64) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query(
        "UPDATE servers SET enabled = 0, updated_at = datetime('now', 'localtime') WHERE enabled = 1 AND id <> ?",
    )
    .bind(id)
    .execute(executor)
    .await?;
    Ok(())
}
