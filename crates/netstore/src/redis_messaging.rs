//! Messaging through Redis's publish and subscribe.
//!
//! A topic is the channel `<prefix>:msg:<game>:<name>`: the game id is digits ended
//! by a colon, so no name of one game reaches another's. A message is the time it
//! was sent, 8 bytes big-endian, then its bytes. Redis keeps nothing for a
//! subscriber that is not connected, and nor does this: a message published while a
//! subscription's connection is down is lost, which Roblox's "best effort, not
//! guaranteed" delivery allows. The thread connects again, once a second, and
//! subscribes again to every topic it had.

use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

use futures_util::StreamExt;
use placewright_roles::native::worker::RequestWorker;
use placewright_roles::{
    check_request, GameId, Message, Messaging, MessagingError, MessagingEvent, MessagingRequest,
    RequestId, Topic,
};
use redis::aio::{MultiplexedConnection, PubSubSink, PubSubStream};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

use crate::redis_server::{connect, open_url, STOPPED};
use crate::{not_opened, with_runtime, NETWORK_TIMEOUT};

/// The name of the messaging's thread.
const THREAD: &str = "placewright-messaging";

/// How long the thread waits before connecting again after a connection drops.
const RETRY: Duration = Duration::from_secs(1);

/// One game server's messaging through a Redis server. It is `Send`. Dropping it
/// carries out the requests already made, then closes its connections.
pub struct RedisMessaging {
    worker: RequestWorker<MessagingRequest, MessagingEvent>,
}

impl RedisMessaging {
    /// Connects to the Redis server at a URL, `redis://[:password@]host:port`, and
    /// waits for that, so that a server that cannot be reached is an error here.
    /// Every channel starts with `prefix`, [`DEFAULT_PREFIX`](crate::DEFAULT_PREFIX)
    /// unless the Redis server is shared with something else.
    pub fn connect(url: &str, prefix: &str) -> Result<Self, String> {
        let (client, place) = open_url(url)?;
        let prefix = prefix.to_owned();
        // The thread waits for a request and for a message at once, so its requests come
        // on a channel of `tokio`'s.
        let (requests, to_do) = unbounded_channel();
        let hand = move |request| {
            let _ = requests.send(request);
        };
        let stopped = "the messaging's thread stopped";
        let worker = RequestWorker::open_with(THREAD, stopped, hand, move |opened, events| {
            with_runtime(THREAD, |runtime| {
                runtime.block_on(async {
                    let publisher = match connect(&client).await {
                        Ok(publisher) => publisher,
                        Err(why) => {
                            return opened.tell(Err(format!("cannot reach {place}: {why}")));
                        }
                    };
                    opened.tell(Ok(()));
                    let mut worker = Worker {
                        client,
                        prefix,
                        publisher: Some(publisher),
                        sink: None,
                        stream: None,
                        topics: BTreeMap::new(),
                        events,
                    };
                    worker.run(to_do).await;
                });
            });
        })
        .map_err(|error| not_opened(THREAD, STOPPED.to_owned(), error))?;
        Ok(RedisMessaging { worker })
    }
}

impl Messaging for RedisMessaging {
    fn request(&mut self, request: MessagingRequest) -> RequestId {
        self.worker.request(request)
    }

    fn poll(&mut self) -> Vec<MessagingEvent> {
        self.worker.poll()
    }
}

/// The thread's side: one connection to publish on, and one held in subscribe
/// mode, made when the first topic is subscribed to.
struct Worker {
    client: redis::Client,
    prefix: String,
    publisher: Option<MultiplexedConnection>,
    sink: Option<PubSubSink>,
    stream: Option<PubSubStream>,
    /// The topics subscribed to, by channel name.
    topics: BTreeMap<Vec<u8>, Topic>,
    events: Sender<MessagingEvent>,
}

impl Worker {
    async fn run(&mut self, mut requests: UnboundedReceiver<(RequestId, MessagingRequest)>) {
        loop {
            let lost = self.sink.is_none() && !self.topics.is_empty();
            tokio::select! {
                request = requests.recv() => {
                    let Some((id, request)) = request else { break };
                    let outcome = self.carry_out(request).await;
                    let _ = self.events.send(MessagingEvent::Done(id, outcome));
                }
                message = next(&mut self.stream), if self.stream.is_some() => match message {
                    Some(message) => self.deliver(&message),
                    // The connection dropped: what is published until it is back is lost.
                    None => {
                        self.sink = None;
                        self.stream = None;
                    }
                },
                () = tokio::time::sleep(RETRY), if lost => {
                    let _ = self.resubscribe().await;
                }
            }
        }
    }

    fn channel(&self, topic: &Topic) -> Vec<u8> {
        let GameId(game) = topic.game;
        let mut channel = format!("{}:msg:{game}:", self.prefix).into_bytes();
        channel.extend_from_slice(topic.name.as_bytes());
        channel
    }

    fn deliver(&self, message: &redis::Msg) {
        let Some(topic) = self.topics.get(message.get_channel_name().as_bytes()) else {
            return;
        };
        let payload = message.get_payload_bytes();
        let Some((sent, data)) = payload.split_first_chunk::<8>() else {
            return;
        };
        let _ = self.events.send(MessagingEvent::Message(Message {
            topic: topic.clone(),
            data: data.to_vec(),
            sent_ms: u64::from_be_bytes(*sent),
        }));
    }

    async fn carry_out(&mut self, request: MessagingRequest) -> Result<(), MessagingError> {
        check_request(&request)?;
        match request {
            MessagingRequest::Publish {
                topic,
                data,
                sent_ms,
            } => {
                let mut payload = sent_ms.to_be_bytes().to_vec();
                payload.extend_from_slice(&data);
                let channel = self.channel(&topic);
                self.publish(&channel, &payload).await
            }
            MessagingRequest::Subscribe(topic) => {
                let channel = self.channel(&topic);
                if self.topics.contains_key(&channel) && self.sink.is_some() {
                    return Ok(());
                }
                self.topics.insert(channel.clone(), topic);
                if self.sink.is_none() {
                    // Subscribes to every topic, this one too.
                    return self.resubscribe().await.inspect_err(|_| {
                        self.topics.remove(&channel);
                    });
                }
                let outcome = match &mut self.sink {
                    Some(sink) => timed(sink.subscribe(&channel)).await,
                    None => Ok(()),
                };
                outcome.inspect_err(|_| {
                    self.topics.remove(&channel);
                    self.sink = None;
                    self.stream = None;
                })
            }
            MessagingRequest::Unsubscribe(topic) => {
                let channel = self.channel(&topic);
                if self.topics.remove(&channel).is_some() {
                    if let Some(sink) = &mut self.sink {
                        if timed(sink.unsubscribe(&channel)).await.is_err() {
                            // Its messages are dropped as they come; the next
                            // connection does not subscribe to it.
                            self.sink = None;
                            self.stream = None;
                        }
                    }
                }
                Ok(())
            }
        }
    }

    async fn publish(&mut self, channel: &[u8], payload: &[u8]) -> Result<(), MessagingError> {
        if self.publisher.is_none() {
            self.publisher = Some(
                connect(&self.client)
                    .await
                    .map_err(MessagingError::Failed)?,
            );
        }
        let Some(publisher) = &mut self.publisher else {
            return Err(MessagingError::Failed("no connection".to_owned()));
        };
        let mut command = redis::cmd("PUBLISH");
        command.arg(channel).arg(payload);
        match timed(command.query_async::<i64>(publisher)).await {
            Ok(_) => Ok(()),
            Err(error) => {
                // The next publish connects again.
                self.publisher = None;
                Err(error)
            }
        }
    }

    /// Makes a new subscribe connection and subscribes to every topic on it.
    async fn resubscribe(&mut self) -> Result<(), MessagingError> {
        self.sink = None;
        self.stream = None;
        let pubsub =
            match tokio::time::timeout(NETWORK_TIMEOUT, self.client.get_async_pubsub()).await {
                Ok(Ok(pubsub)) => pubsub,
                Ok(Err(error)) => {
                    return Err(MessagingError::Failed(format!(
                        "cannot reach the Redis server: {error}"
                    )))
                }
                Err(_) => {
                    return Err(MessagingError::Failed(
                        "the Redis server did not answer in time".to_owned(),
                    ))
                }
            };
        let (mut sink, stream) = pubsub.split();
        for channel in self.topics.keys() {
            timed(sink.subscribe(channel)).await?;
        }
        self.sink = Some(sink);
        self.stream = Some(stream);
        Ok(())
    }
}

/// The next message on the subscribe connection; `None` once it has dropped.
async fn next(stream: &mut Option<PubSubStream>) -> Option<redis::Msg> {
    match stream {
        Some(stream) => stream.next().await,
        None => std::future::pending().await,
    }
}

/// A Redis call given at most [`NETWORK_TIMEOUT`].
async fn timed<T>(
    call: impl std::future::Future<Output = redis::RedisResult<T>>,
) -> Result<T, MessagingError> {
    match tokio::time::timeout(NETWORK_TIMEOUT, call).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(MessagingError::Failed(format!(
            "the Redis server failed: {error}"
        ))),
        Err(_) => Err(MessagingError::Failed(
            "the Redis server did not answer in time".to_owned(),
        )),
    }
}
