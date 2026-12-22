use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{SEC_WEBSOCKET_PROTOCOL, USER_AGENT};

use crate::client::DEFAULT_USER_AGENT;
use crate::models::{MarketOrder, OrderSide, UserStatus};
use crate::store::{MarketStore, epoch_now};
use crate::{Error, Result};

pub const DEFAULT_WS_URL: &str = "wss://ws.warframe.market/socket";

#[derive(Debug, Clone)]
pub struct WsConfig {
    pub ws_url: String,
    pub user_agent: String,
    pub idle_timeout: Duration,
    pub max_subscriptions: usize,
    pub max_reconnects: u32,
}

impl Default for WsConfig {
    fn default() -> Self {
        Self {
            ws_url: DEFAULT_WS_URL.to_string(),
            user_agent: DEFAULT_USER_AGENT.to_string(),
            idle_timeout: Duration::from_secs(1800),
            max_subscriptions: 25,
            max_reconnects: 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamState {
    Stopped,
    Connecting,
    Connected,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamStatus {
    pub state: StreamState,
    pub subscribed_items: Vec<String>,
    pub events_received: u64,
    pub last_event_at: Option<i64>,
    pub reconnect_attempts: u32,
    pub last_error: Option<String>,
}

impl Default for StreamStatus {
    fn default() -> Self {
        Self {
            state: StreamState::Stopped,
            subscribed_items: Vec::new(),
            events_received: 0,
            last_event_at: None,
            reconnect_attempts: 0,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StreamEvent {
    Status {
        status: StreamStatus,
    },
    OrderDelta {
        url_name: String,
        action: String,
        order_id: String,
        platinum: Option<i64>,
        order_type: Option<OrderSide>,
    },
}

struct ActiveSession {
    session_id: u64,
    stop_tx: watch::Sender<bool>,
    handle: JoinHandle<()>,
}

struct ManagerInner {
    status: StreamStatus,
    session: Option<ActiveSession>,
    next_session_id: u64,
}

pub struct LiveStreamManager {
    store: Arc<MarketStore>,
    config: WsConfig,
    inner: Arc<Mutex<ManagerInner>>,
    events_tx: broadcast::Sender<StreamEvent>,
}

impl LiveStreamManager {
    pub fn new(store: Arc<MarketStore>, config: WsConfig) -> Self {
        let (events_tx, _) = broadcast::channel(256);
        Self {
            store,
            config,
            inner: Arc::new(Mutex::new(ManagerInner {
                status: StreamStatus::default(),
                session: None,
                next_session_id: 1,
            })),
            events_tx,
        }
    }

    pub fn with_defaults(store: Arc<MarketStore>) -> Self {
        Self::new(store, WsConfig::default())
    }

    pub fn status(&self) -> StreamStatus {
        let guard = self.inner.lock().expect("stream mutex poisoned");
        guard.status.clone()
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<StreamEvent> {
        self.events_tx.subscribe()
    }

    pub async fn start(&self, url_names: Vec<String>) -> Result<StreamStatus> {
        let mut seen = HashSet::new();
        let mut targets = Vec::new();
        let cap = self.config.max_subscriptions.max(1);
        for raw in url_names {
            let slug = raw.trim();
            if slug.is_empty() {
                continue;
            }
            if seen.insert(slug.to_string()) {
                targets.push(slug.to_string());
                if targets.len() >= cap {
                    break;
                }
            }
        }

        // Stop any existing session cleanly without holding MutexGuard across .await.
        let prev_session = {
            let mut guard = self.inner.lock().expect("stream mutex poisoned");
            guard.session.take()
        };
        if let Some(prev) = prev_session {
            let _ = prev.stop_tx.send(true);
            let _ = prev.handle.await;
        }

        // Validate URL & User-Agent eagerly before spawning.
        let _ = build_ws_request(&self.config.ws_url, &self.config.user_agent)?;

        let (stop_tx, stop_rx) = watch::channel(false);
        let (session_id, initial_status) = {
            let mut guard = self.inner.lock().expect("stream mutex poisoned");
            let sid = guard.next_session_id;
            guard.next_session_id += 1;
            guard.status = StreamStatus {
                state: StreamState::Connecting,
                subscribed_items: targets.clone(),
                events_received: 0,
                last_event_at: None,
                reconnect_attempts: 0,
                last_error: None,
            };
            (sid, guard.status.clone())
        };

        let _ = self.events_tx.send(StreamEvent::Status {
            status: initial_status.clone(),
        });

        let store = Arc::clone(&self.store);
        let config = self.config.clone();
        let inner = Arc::clone(&self.inner);
        let events_tx = self.events_tx.clone();

        let handle = tokio::spawn(async move {
            run_ws_loop(session_id, targets, store, config, inner, events_tx, stop_rx).await;
        });

        {
            let mut guard = self.inner.lock().expect("stream mutex poisoned");
            if guard.status.state != StreamState::Stopped {
                guard.session = Some(ActiveSession {
                    session_id,
                    stop_tx,
                    handle,
                });
            } else {
                let _ = stop_tx.send(true);
            }
        }

        Ok(initial_status)
    }

    pub async fn stop(&self) -> StreamStatus {
        let session = {
            let mut guard = self.inner.lock().expect("stream mutex poisoned");
            guard.session.take()
        };

        if let Some(s) = session {
            let _ = s.stop_tx.send(true);
            let _ = s.handle.await;
        }

        let status = {
            let mut guard = self.inner.lock().expect("stream mutex poisoned");
            guard.status.state = StreamState::Stopped;
            guard.status.clone()
        };

        let _ = self.events_tx.send(StreamEvent::Status {
            status: status.clone(),
        });
        status
    }
}

static NEXT_CMD_ID: AtomicU64 = AtomicU64::new(1);

fn next_cmd_id() -> String {
    format!("wfm-{}", NEXT_CMD_ID.fetch_add(1, Ordering::Relaxed))
}

fn normalize_platform(platform: Option<&str>) -> &str {
    platform
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("pc")
}

pub fn subscribe_new_orders_message(platform: Option<&str>, crossplay: bool) -> String {
    serde_json::json!({
        "route": "@wfm|cmd/subscribe/newOrders",
        "id": next_cmd_id(),
        "payload": {
            "platform": normalize_platform(platform),
            "crossplay": crossplay
        }
    })
    .to_string()
}

pub fn unsubscribe_new_orders_message(platform: Option<&str>, crossplay: bool) -> String {
    serde_json::json!({
        "route": "@wfm|cmd/unsubscribe/newOrders",
        "id": next_cmd_id(),
        "payload": {
            "platform": normalize_platform(platform),
            "crossplay": crossplay
        }
    })
    .to_string()
}

pub fn subscribe_item_message(slug: &str) -> String {
    serde_json::json!({
        "route": "@wfm|cmd/subscribe/item",
        "id": next_cmd_id(),
        "payload": { "itemId": slug }
    })
    .to_string()
}

pub fn unsubscribe_item_message(slug: &str) -> String {
    serde_json::json!({
        "route": "@wfm|cmd/unsubscribe/item",
        "id": next_cmd_id(),
        "payload": { "itemId": slug }
    })
    .to_string()
}

fn build_ws_request(
    ws_url: &str,
    user_agent: &str,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>> {
    let mut req = ws_url
        .into_client_request()
        .map_err(|e| Error::Ws(format!("invalid websocket URL '{ws_url}': {e}")))?;
    let ua = if user_agent.trim().is_empty() {
        DEFAULT_USER_AGENT
    } else {
        user_agent.trim()
    };
    let ua_val = ua
        .parse()
        .map_err(|e| Error::Ws(format!("invalid User-Agent header: {e}")))?;
    req.headers_mut().insert(USER_AGENT, ua_val);
    let proto_val = "wfm"
        .parse()
        .map_err(|e| Error::Ws(format!("invalid Sec-WebSocket-Protocol header: {e}")))?;
    req.headers_mut().insert(SEC_WEBSOCKET_PROTOCOL, proto_val);
    Ok(req)
}

fn update_status_if_current(
    inner: &Arc<Mutex<ManagerInner>>,
    events_tx: &broadcast::Sender<StreamEvent>,
    session_id: u64,
    f: impl FnOnce(&mut StreamStatus),
) -> bool {
    let updated = {
        let mut guard = inner.lock().expect("stream mutex poisoned");
        let is_current = guard
            .session
            .as_ref()
            .is_none_or(|s| s.session_id == session_id);
        if !is_current {
            return false;
        }
        f(&mut guard.status);
        guard.status.clone()
    };
    let _ = events_tx.send(StreamEvent::Status { status: updated });
    true
}

async fn run_ws_loop(
    session_id: u64,
    targets: Vec<String>,
    store: Arc<MarketStore>,
    config: WsConfig,
    inner: Arc<Mutex<ManagerInner>>,
    events_tx: broadcast::Sender<StreamEvent>,
    mut stop_rx: watch::Receiver<bool>,
) {
    let mut reconnect_attempts = 0_u32;
    let target_set: HashSet<String> = targets.into_iter().collect();

    loop {
        if *stop_rx.borrow() {
            break;
        }

        let req = match build_ws_request(&config.ws_url, &config.user_agent) {
            Ok(r) => r,
            Err(e) => {
                update_status_if_current(&inner, &events_tx, session_id, |st| {
                    st.state = StreamState::Error;
                    st.last_error = Some(e.to_string());
                });
                break;
            }
        };

        let connect_res = tokio::select! {
            res = connect_async(req) => res,
            _ = stop_rx.changed() => break,
        };

        match connect_res {
            Ok((mut ws_stream, _)) => {
                reconnect_attempts = 0;
                update_status_if_current(&inner, &events_tx, session_id, |st| {
                    st.state = StreamState::Connected;
                    st.reconnect_attempts = 0;
                    st.last_error = None;
                });

                let mut send_failed = false;
                let sub_msg = subscribe_new_orders_message(Some("pc"), true);
                if let Err(e) = ws_stream.send(Message::Text(sub_msg.into())).await {
                    update_status_if_current(&inner, &events_tx, session_id, |st| {
                        st.last_error = Some(format!("subscribe send failed: {e}"));
                    });
                    send_failed = true;
                }

                if !send_failed {
                    let idle = tokio::time::sleep(config.idle_timeout);
                    tokio::pin!(idle);

                    loop {
                        tokio::select! {
                            _ = &mut idle => {
                                let unsub_msg = unsubscribe_new_orders_message(Some("pc"), true);
                                let _ = ws_stream.send(Message::Text(unsub_msg.into())).await;
                                let _ = ws_stream.close(None).await;
                                update_status_if_current(&inner, &events_tx, session_id, |st| {
                                    st.state = StreamState::Stopped;
                                    st.last_error = None;
                                });
                                return;
                            }
                            _ = stop_rx.changed() => {
                                if *stop_rx.borrow() {
                                    let unsub_msg = unsubscribe_new_orders_message(Some("pc"), true);
                                    let _ = ws_stream.send(Message::Text(unsub_msg.into())).await;
                                    let _ = ws_stream.close(None).await;
                                    update_status_if_current(&inner, &events_tx, session_id, |st| {
                                        st.state = StreamState::Stopped;
                                    });
                                    return;
                                }
                            }
                            frame = ws_stream.next() => {
                                match frame {
                                    Some(Ok(Message::Text(text))) => {
                                        idle.as_mut().reset(tokio::time::Instant::now() + config.idle_timeout);
                                        match process_ws_text_frame(&store, &text, Some(&target_set)) {
                                            FrameOutcome::Delta(delta) => {
                                                let now = epoch_now();
                                                let status_snap = {
                                                    let mut guard = inner.lock().expect("stream mutex poisoned");
                                                    let is_current = guard
                                                        .session
                                                        .as_ref()
                                                        .is_none_or(|s| s.session_id == session_id);
                                                    if is_current {
                                                        guard.status.events_received += 1;
                                                        guard.status.last_event_at = Some(now);
                                                        Some(guard.status.clone())
                                                    } else {
                                                        None
                                                    }
                                                };
                                                let _ = events_tx.send(delta);
                                                if let Some(status) = status_snap {
                                                    let _ = events_tx.send(StreamEvent::Status { status });
                                                }
                                            }
                                            FrameOutcome::Error(err_msg) => {
                                                update_status_if_current(&inner, &events_tx, session_id, |st| {
                                                    st.last_error = Some(err_msg);
                                                });
                                            }
                                            FrameOutcome::Ignored => {}
                                        }
                                    }
                                    Some(Ok(Message::Ping(payload))) => {
                                        idle.as_mut().reset(tokio::time::Instant::now() + config.idle_timeout);
                                        let _ = ws_stream.send(Message::Pong(payload)).await;
                                    }
                                    Some(Ok(Message::Pong(_))) => {
                                        idle.as_mut().reset(tokio::time::Instant::now() + config.idle_timeout);
                                    }
                                    Some(Ok(Message::Close(_))) | None => {
                                        break;
                                    }
                                    Some(Ok(_)) => {}
                                    Some(Err(e)) => {
                                        update_status_if_current(&inner, &events_tx, session_id, |st| {
                                            st.last_error = Some(format!("ws frame error: {e}"));
                                        });
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Err(e) => {
                update_status_if_current(&inner, &events_tx, session_id, |st| {
                    st.state = StreamState::Error;
                    st.last_error = Some(format!("ws connect failed: {e}"));
                });
            }
        }

        if *stop_rx.borrow() {
            break;
        }

        if reconnect_attempts >= config.max_reconnects {
            update_status_if_current(&inner, &events_tx, session_id, |st| {
                st.state = StreamState::Stopped;
            });
            break;
        }

        reconnect_attempts += 1;
        let shift = (reconnect_attempts - 1).min(4);
        let backoff_secs = (2_u64 << shift).min(32);
        update_status_if_current(&inner, &events_tx, session_id, |st| {
            st.state = StreamState::Connecting;
            st.reconnect_attempts = reconnect_attempts;
        });

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
            _ = stop_rx.changed() => break,
        }
    }

    update_status_if_current(&inner, &events_tx, session_id, |st| {
        st.state = StreamState::Stopped;
    });
}

#[derive(Debug, Deserialize)]
struct WsEnvelope {
    #[serde(rename = "type", alias = "route")]
    msg_type: String,
    #[serde(default)]
    payload: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct WsOrderUserWire {
    #[serde(alias = "ingameName", default)]
    ingame_name: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    crossplay: Option<bool>,
    #[serde(default)]
    reputation: Option<i64>,
    #[serde(default)]
    status: Option<UserStatus>,
}

#[derive(Debug, Deserialize)]
struct WsOrderWire {
    #[serde(alias = "orderId", alias = "order_id", default)]
    id: Option<String>,
    #[serde(alias = "urlName", alias = "slug", alias = "itemSlug", alias = "item_slug", default)]
    url_name: Option<String>,
    #[serde(alias = "itemId", alias = "item_id", default)]
    item_id: Option<String>,
    #[serde(rename = "type", alias = "orderType", alias = "order_type", default)]
    order_type: Option<OrderSide>,
    #[serde(default)]
    platinum: Option<i64>,
    #[serde(default)]
    quantity: Option<i64>,
    #[serde(alias = "perTrade", default)]
    per_trade: Option<i64>,
    #[serde(alias = "mod_rank", alias = "modRank", default)]
    rank: Option<i64>,
    #[serde(default)]
    subtype: Option<String>,
    #[serde(alias = "amberStars", default)]
    amber_stars: Option<i64>,
    #[serde(alias = "cyanStars", default)]
    cyan_stars: Option<i64>,
    #[serde(default)]
    visible: Option<bool>,
    #[serde(alias = "userStatus", default)]
    user_status: Option<UserStatus>,
    #[serde(alias = "ingameName", default)]
    ingame_name: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    crossplay: Option<bool>,
    #[serde(default)]
    reputation: Option<i64>,
    #[serde(alias = "updatedAt", alias = "lastUpdate", alias = "last_update", default)]
    updated_at: Option<String>,
    #[serde(default)]
    user: Option<WsOrderUserWire>,
}

enum FrameOutcome {
    Delta(StreamEvent),
    Error(String),
    Ignored,
}

fn is_ack_or_heartbeat_route(route: &str) -> bool {
    route == "@wfm|cmd/subscribe/newOrders:ok"
        || route == "@wfm|cmd/unsubscribe/newOrders:ok"
        || route == "@wfm|event/reports/online"
        || route.ends_with(":ok")
}

fn is_error_route(route: &str) -> bool {
    route.starts_with("@ws:error/")
        || route == "@wfm|protect/error"
        || route.ends_with(":error")
}

fn extract_error_message(route: &str, payload: &serde_json::Value) -> String {
    if let Some(s) = payload.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return format!("{route}: {s}");
    }
    for key in ["message", "error", "reason", "detail"] {
        if let Some(s) = payload
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return format!("{route}: {s}");
        }
    }
    if !payload.is_null()
        && let Ok(serialized) = serde_json::to_string(payload)
        && serialized != "{}"
    {
        return format!("{route}: {serialized}");
    }
    route.to_string()
}

pub fn handle_ws_text_frame(store: &MarketStore, text: &str) -> Option<StreamEvent> {
    match process_ws_text_frame(store, text, None) {
        FrameOutcome::Delta(ev) => Some(ev),
        FrameOutcome::Error(_) | FrameOutcome::Ignored => None,
    }
}

fn process_ws_text_frame(
    store: &MarketStore,
    text: &str,
    target_filter: Option<&HashSet<String>>,
) -> FrameOutcome {
    let Ok(env) = serde_json::from_str::<WsEnvelope>(text) else {
        return FrameOutcome::Ignored;
    };
    let msg_type = env.msg_type.trim();

    if is_ack_or_heartbeat_route(msg_type) {
        return FrameOutcome::Ignored;
    }

    if is_error_route(msg_type) {
        return FrameOutcome::Error(extract_error_message(msg_type, &env.payload));
    }

    if msg_type == "@wfm|event/subscriptions/newOrder"
        || msg_type == "@wfm|event/subscriptions/orderUpdated"
        || msg_type == "@WS/ORDERS/NEW"
        || msg_type == "@WS/ORDERS/UPDATE"
        || msg_type == "@WS/SUBSCRIPTIONS/MOST_RECENT/NEW_ORDER"
        || msg_type == "@WS/SUBSCRIPTIONS/MOST_RECENT/UPDATE_ORDER"
    {
        let action = if msg_type == "@wfm|event/subscriptions/newOrder" || msg_type.contains("NEW") {
            "new"
        } else {
            "update"
        };
        let payload_slug = extract_slug(&env.payload);
        let order_val = env.payload.get("order").unwrap_or(&env.payload);
        let Ok(wire) = serde_json::from_value::<WsOrderWire>(order_val.clone()) else {
            return FrameOutcome::Ignored;
        };

        let direct_slug = wire
            .url_name
            .clone()
            .or(payload_slug)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let slug = match direct_slug {
            Some(s) => s,
            None => {
                let item_id = wire
                    .item_id
                    .clone()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| extract_item_id(&env.payload));
                let Some(iid) = item_id else {
                    return FrameOutcome::Ignored;
                };
                let Ok(Some(resolved)) = store.resolve_url_name_by_id(&iid) else {
                    return FrameOutcome::Ignored;
                };
                resolved
            }
        };

        if let Some(targets) = target_filter
            && !targets.is_empty()
            && !targets.contains(&slug)
        {
            return FrameOutcome::Ignored;
        }

        let Some(id) = wire
            .id
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            return FrameOutcome::Ignored;
        };
        let Some(order_type) = wire.order_type else {
            return FrameOutcome::Ignored;
        };
        let Some(platinum) = wire.platinum else {
            return FrameOutcome::Ignored;
        };
        let quantity = wire.quantity.unwrap_or(1);

        let user = wire.user.as_ref();
        let order = MarketOrder {
            id: id.clone(),
            url_name: slug.clone(),
            order_type,
            platinum,
            quantity,
            per_trade: wire.per_trade.unwrap_or(1).max(1),
            rank: wire.rank.unwrap_or(-1),
            subtype: wire.subtype,
            amber_stars: wire.amber_stars,
            cyan_stars: wire.cyan_stars,
            visible: wire.visible.unwrap_or(true),
            user_status: wire
                .user_status
                .or_else(|| user.and_then(|u| u.status))
                .unwrap_or(UserStatus::InGame),
            ingame_name: wire
                .ingame_name
                .or_else(|| user.and_then(|u| u.ingame_name.clone()))
                .unwrap_or_else(|| "unknown".to_string()),
            platform: wire
                .platform
                .or_else(|| user.and_then(|u| u.platform.clone()))
                .unwrap_or_else(|| "pc".to_string()),
            crossplay: wire
                .crossplay
                .or_else(|| user.and_then(|u| u.crossplay))
                .unwrap_or(true),
            reputation: wire
                .reputation
                .or_else(|| user.and_then(|u| u.reputation))
                .unwrap_or(0),
            updated_at: wire.updated_at.unwrap_or_default(),
        };

        if store.upsert_live_order(&slug, &order).is_ok() {
            return FrameOutcome::Delta(StreamEvent::OrderDelta {
                url_name: slug,
                action: action.to_string(),
                order_id: id,
                platinum: Some(platinum),
                order_type: Some(order_type),
            });
        }
    } else if msg_type == "@wfm|event/subscriptions/orderRemoved"
        || msg_type == "@WS/ORDERS/REMOVE"
        || msg_type == "@WS/SUBSCRIPTIONS/MOST_RECENT/REMOVE_ORDER"
    {
        let Some(order_id) = extract_order_id(&env.payload)
            .or_else(|| env.payload.get("order").and_then(extract_order_id))
        else {
            return FrameOutcome::Ignored;
        };

        let slug = extract_slug(&env.payload)
            .or_else(|| env.payload.get("order").and_then(extract_slug))
            .or_else(|| {
                extract_item_id(&env.payload)
                    .or_else(|| env.payload.get("order").and_then(extract_item_id))
                    .and_then(|iid| store.resolve_url_name_by_id(&iid).ok().flatten())
            })
            .or_else(|| store.live_order_slug(&order_id).ok().flatten())
            .unwrap_or_default();

        if let Some(targets) = target_filter
            && !targets.is_empty()
            && (slug.is_empty() || !targets.contains(&slug))
        {
            return FrameOutcome::Ignored;
        }

        if store.delete_live_order(&slug, &order_id).unwrap_or(false) {
            return FrameOutcome::Delta(StreamEvent::OrderDelta {
                url_name: slug,
                action: "remove".to_string(),
                order_id,
                platinum: None,
                order_type: None,
            });
        }
    }

    FrameOutcome::Ignored
}

fn extract_item_id(val: &serde_json::Value) -> Option<String> {
    for key in ["itemId", "item_id"] {
        if let Some(s) = val.get(key).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    if let Some(item) = val.get("item") {
        return extract_item_id(item);
    }
    None
}

fn extract_slug(val: &serde_json::Value) -> Option<String> {
    for key in ["url_name", "urlName", "slug", "item_slug", "itemSlug"] {
        if let Some(s) = val.get(key).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    if let Some(item) = val.get("item") {
        return extract_slug(item);
    }
    None
}

fn extract_order_id(val: &serde_json::Value) -> Option<String> {
    for key in ["id", "order_id", "orderId"] {
        if let Some(s) = val.get(key).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::models::CatalogItem;

    fn temp_db_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "wfm_ws_unit_{name}_{}_{nanos}.db",
            std::process::id()
        ))
    }

    fn cleanup_db(path: &PathBuf) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn test_build_ws_request_sets_subprotocol_and_user_agent() {
        let req = build_ws_request(DEFAULT_WS_URL, "wfm-unit-test/2.0").unwrap();
        assert_eq!(
            req.headers()
                .get(SEC_WEBSOCKET_PROTOCOL)
                .and_then(|v| v.to_str().ok()),
            Some("wfm")
        );
        assert_eq!(
            req.headers().get(USER_AGENT).and_then(|v| v.to_str().ok()),
            Some("wfm-unit-test/2.0")
        );

        let fallback_req = build_ws_request(DEFAULT_WS_URL, "   ").unwrap();
        assert_eq!(
            fallback_req
                .headers()
                .get(USER_AGENT)
                .and_then(|v| v.to_str().ok()),
            Some(DEFAULT_USER_AGENT)
        );
    }

    #[test]
    fn test_v2_command_envelopes() {
        let sub: serde_json::Value =
            serde_json::from_str(&subscribe_new_orders_message(None, true)).unwrap();
        assert_eq!(sub["route"], "@wfm|cmd/subscribe/newOrders");
        assert!(sub["id"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(sub["payload"]["platform"], "pc");
        assert_eq!(sub["payload"]["crossplay"], true);

        let unsub: serde_json::Value =
            serde_json::from_str(&unsubscribe_new_orders_message(Some("ps4"), false)).unwrap();
        assert_eq!(unsub["route"], "@wfm|cmd/unsubscribe/newOrders");
        assert!(unsub["id"].as_str().is_some_and(|s| !s.is_empty()));
        assert_eq!(unsub["payload"]["platform"], "ps4");
        assert_eq!(unsub["payload"]["crossplay"], false);

        let sub_item: serde_json::Value =
            serde_json::from_str(&subscribe_item_message("ash_prime_set")).unwrap();
        assert_eq!(sub_item["route"], "@wfm|cmd/subscribe/item");
        assert_eq!(sub_item["payload"]["itemId"], "ash_prime_set");

        let unsub_item: serde_json::Value =
            serde_json::from_str(&unsubscribe_item_message("ash_prime_set")).unwrap();
        assert_eq!(unsub_item["route"], "@wfm|cmd/unsubscribe/item");
        assert_eq!(unsub_item["payload"]["itemId"], "ash_prime_set");
    }

    #[test]
    fn test_handle_v2_events_itemid_lookup_acks_errors_and_legacy_fallback() {
        let db_path = temp_db_path("v2_events");
        let store = MarketStore::open(&db_path).unwrap();
        store
            .save_catalog(&[CatalogItem {
                id: Some("54a73e6be779893a797fff22".into()),
                url_name: "blind_rage".into(),
                item_name: "Blind Rage".into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: Some(10),
            }])
            .unwrap();

        // Acks & online heartbeat ignored cleanly without error
        for frame in [
            r#"{"route":"@wfm|cmd/subscribe/newOrders:ok","id":"wfm-1","payload":{"platform":"pc","crossplay":true}}"#,
            r#"{"route":"@wfm|cmd/unsubscribe/newOrders:ok","id":"wfm-2","payload":{}}"#,
            r#"{"route":"@wfm|event/reports/online","payload":{"connected":1234}}"#,
        ] {
            assert!(matches!(
                process_ws_text_frame(&store, frame, None),
                FrameOutcome::Ignored
            ));
        }

        // Error route extracts error string cleanly
        match process_ws_text_frame(
            &store,
            r#"{"route":"@wfm|cmd/subscribe/newOrders:error","payload":{"message":"invalid platform"}}"#,
            None,
        ) {
            FrameOutcome::Error(msg) => assert!(msg.contains("invalid platform")),
            _ => panic!("expected error outcome"),
        }
        match process_ws_text_frame(
            &store,
            r#"{"route":"@wfm|protect/error","payload":"rate limited"}"#,
            None,
        ) {
            FrameOutcome::Error(msg) => assert!(msg.contains("rate limited")),
            _ => panic!("expected protect error outcome"),
        }

        // v2 newOrder with itemId resolved via catalog (user.slug must NOT be mistaken for item slug!)
        let new_order = r#"{
            "route": "@wfm|event/subscriptions/newOrder",
            "payload": {
                "id": "ord_v2_1",
                "type": "sell",
                "platinum": 25,
                "quantity": 2,
                "perTrade": 1,
                "rank": 0,
                "visible": true,
                "updatedAt": "2026-12-22T00:00:00Z",
                "itemId": "54a73e6be779893a797fff22",
                "user": {
                    "id": "u1",
                    "ingameName": "V2Seller",
                    "slug": "v2seller_user_slug",
                    "reputation": 12,
                    "platform": "pc",
                    "crossplay": true,
                    "status": "ingame"
                }
            },
            "meta": { "stream": "newOrders", "revision": 1 }
        }"#;
        let ev1 = handle_ws_text_frame(&store, new_order).unwrap();
        match ev1 {
            StreamEvent::OrderDelta {
                url_name,
                action,
                order_id,
                platinum,
                order_type,
            } => {
                assert_eq!(url_name, "blind_rage");
                assert_eq!(action, "new");
                assert_eq!(order_id, "ord_v2_1");
                assert_eq!(platinum, Some(25));
                assert_eq!(order_type, Some(OrderSide::Sell));
            }
            _ => panic!("expected OrderDelta"),
        }

        // v2 orderUpdated with itemId
        let upd_order = r#"{
            "route": "@wfm|event/subscriptions/orderUpdated",
            "payload": {
                "id": "ord_v2_1",
                "type": "sell",
                "platinum": 22,
                "quantity": 1,
                "itemId": "54a73e6be779893a797fff22",
                "user": { "ingameName": "V2Seller", "status": "ingame" }
            }
        }"#;
        let ev2 = handle_ws_text_frame(&store, upd_order).unwrap();
        match ev2 {
            StreamEvent::OrderDelta {
                url_name,
                action,
                platinum,
                ..
            } => {
                assert_eq!(url_name, "blind_rage");
                assert_eq!(action, "update");
                assert_eq!(platinum, Some(22));
            }
            _ => panic!("expected update delta"),
        }

        // Target filtering ignores non-subscribed items before touching SQLite
        let mut filter = HashSet::new();
        filter.insert("other_item".to_string());
        assert!(matches!(
            process_ws_text_frame(&store, new_order, Some(&filter)),
            FrameOutcome::Ignored
        ));
        let (_, orders_after_filtered) = store.load_orders("blind_rage").unwrap();
        assert_eq!(orders_after_filtered[0].platinum, 22);

        // v2 orderRemoved with id only -> resolves slug from live_orders!
        let rem_order = r#"{
            "route": "@wfm|event/subscriptions/orderRemoved",
            "payload": { "id": "ord_v2_1" }
        }"#;
        let ev3 = handle_ws_text_frame(&store, rem_order).unwrap();
        match ev3 {
            StreamEvent::OrderDelta {
                url_name,
                action,
                order_id,
                ..
            } => {
                assert_eq!(url_name, "blind_rage");
                assert_eq!(action, "remove");
                assert_eq!(order_id, "ord_v2_1");
            }
            _ => panic!("expected remove delta"),
        }
        assert!(store.load_orders("blind_rage").unwrap().1.is_empty());

        // Legacy @WS/... backward compatibility
        let legacy = r#"{
            "type": "@WS/ORDERS/NEW",
            "payload": {
                "url_name": "blind_rage",
                "order": {
                    "id": "ord_leg_1",
                    "type": "buy",
                    "platinum": 15,
                    "quantity": 1,
                    "user": { "ingameName": "LegBuyer", "status": "ingame" }
                }
            }
        }"#;
        assert!(handle_ws_text_frame(&store, legacy).is_some());

        cleanup_db(&db_path);
    }
}
