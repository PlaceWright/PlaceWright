//! What both Redis stores reach their server by.

use redis::aio::MultiplexedConnection;

use crate::NETWORK_TIMEOUT;

/// Reads a URL: a client that has not connected yet, and where it points, without
/// user or password, for errors. An error names nothing of the URL, which may hold a
/// password.
pub fn open_url(url: &str) -> Result<(redis::Client, String), String> {
    let client = redis::Client::open(url).map_err(|_| {
        "the Redis URL does not read as one: it is `redis://:password@host:port`".to_owned()
    })?;
    let place = format!(
        "the Redis server at {}",
        client.get_connection_info().addr()
    );
    Ok((client, place))
}

/// Connects, waiting at most [`NETWORK_TIMEOUT`].
pub async fn connect(client: &redis::Client) -> Result<MultiplexedConnection, String> {
    match tokio::time::timeout(NETWORK_TIMEOUT, client.get_multiplexed_async_connection()).await {
        Ok(Ok(connection)) => Ok(connection),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err(format!(
            "no answer within {} seconds",
            NETWORK_TIMEOUT.as_secs()
        )),
    }
}

/// What is said when a store's thread ended before it connected.
pub const STOPPED: &str = "cannot reach the Redis server: the thread stopped";
