//! The files that messages carry: taking one with a message, listing the
//! files of a chat and downloading one.
//!
//! Whoever may use the chat may do all three, and nobody else any of them
//! (`require_chat_access`), just as with the messages.

use super::*;
use crate::attachment::{self, MIB};
use axum::body::Body;
use axum::http::Uri;
use axum::http::header::EXPECT;
use hyper::body::Body as _;
use std::pin::Pin;
use std::task::Poll;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// How many files the server takes at a time. Each one is in memory as a
/// whole until it is stored; one more waits its turn.
pub(super) const UPLOADS: usize = 4;

/// How many of them one participant may send. Uploads that hang (a machine
/// that went to sleep, a broken network) hold their turns until their time is
/// over; with this they leave turns to everybody else.
const UPLOADS_OF_ONE: usize = 2;

/// How many downloads the server has under way at a time, and how many of
/// them are of one participant (a browser opens six connections). Each has a
/// part of its file in memory (`db::ATTACHMENT_PART`) and what the system
/// keeps for its connection, for as long as the client takes; one that takes
/// nothing is disconnected only after minutes (`stall.rs`).
const DOWNLOADS: usize = 32;
const DOWNLOADS_OF_ONE: usize = 8;

/// The turns to send or to take a file: those of the server and those of each
/// participant.
pub(super) struct Turns {
    /// What they are for, as the errors say it.
    uploads: bool,
    all: Arc<Semaphore>,
    of_one: usize,
    /// By name; only of participants who have a turn or wait for one.
    of: Mutex<HashMap<String, Arc<Semaphore>>>,
}

/// A turn to send or to take a file. It stands for the memory the file takes, so it goes
/// wherever the bytes go, to the thread that hashes them and through the queue
/// of the database, and ends with them. The request may be gone long before:
/// a client that hangs up drops the handler, not the work it has handed on.
struct Turn {
    _own: OwnedSemaphorePermit,
    _all: OwnedSemaphorePermit,
}

impl Turns {
    pub(super) fn uploads() -> Turns {
        Turns::new(true, UPLOADS, UPLOADS_OF_ONE)
    }

    pub(super) fn downloads() -> Turns {
        Turns::new(false, DOWNLOADS, DOWNLOADS_OF_ONE)
    }

    fn new(uploads: bool, all: usize, of_one: usize) -> Turns {
        Turns {
            uploads,
            all: Arc::new(Semaphore::new(all)),
            of_one,
            of: Mutex::new(HashMap::new()),
        }
    }

    /// How many turns are free: for unit tests only.
    #[cfg(test)]
    pub(super) fn free(&self) -> usize {
        self.all.available_permits()
    }

    /// Waits for a turn of the participant `name`, for `limit` at most.
    async fn turn(&self, name: &str, limit: Duration) -> Result<Turn, ApiError> {
        let until = tokio::time::Instant::now() + limit;
        let own = {
            let mut of = self.of.lock().unwrap_or_else(PoisonError::into_inner);
            // A turn and a wait for one hold the semaphore too.
            of.retain(|_, turns| Arc::strong_count(turns) > 1);
            of.entry(name.to_owned())
                .or_insert_with(|| Arc::new(Semaphore::new(self.of_one)))
                .clone()
        };
        // First the participant's own: whoever waits for that one must not
        // hold a turn that somebody else could use.
        let own = tokio::time::timeout_at(until, own.acquire_owned()).await;
        let Ok(Ok(_own)) = own else {
            return Err(ApiError::unavailable(format!(
                "participant '{name}' is {} {} files already, which is the most at a time: try \
                 again when one of them has ended",
                if self.uploads {
                    "sending"
                } else {
                    "downloading"
                },
                self.of_one
            )));
        };
        let all = tokio::time::timeout_at(until, self.all.clone().acquire_owned()).await;
        let Ok(Ok(_all)) = all else {
            return Err(ApiError::unavailable(if self.uploads {
                "the server is taking other files, try again later"
            } else {
                "the server is sending other files, try again later"
            }));
        };
        Ok(Turn { _own, _all })
    }
}

/// What a slow client gets on top of the time for the body of any request:
/// a second for every so many bytes that may come.
const SLOWEST_UPLOAD: u64 = 128 * 1024;

/// The most that is read and thrown away of a refused upload (`discard`).
const DISCARD: u64 = 64 * MIB;

/// The SHA-256 of a downloaded file, in hexadecimal.
const HEADER_SHA256: &str = header_name!("sha256");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadParams {
    /// The name of the file.
    name: Option<String>,
    /// How many bytes at the start of the body are the text of the message.
    text_bytes: Option<String>,
    to: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    reply_to: Option<String>,
    ack: Option<String>,
    format: Option<String>,
}

/// An upload whose parameters and headers are in order: everything about the
/// new message but its text and its file.
struct Upload {
    chat: String,
    name: String,
    text_bytes: usize,
    /// The most the body may hold: the text and the largest file.
    most: u64,
    to: Option<String>,
    kind: String,
    reply_to: Option<i64>,
    ack: Option<i64>,
    session_id: Option<String>,
    idempotency_key: Option<String>,
    format: Format,
}

fn file_too_large(limits: &attachment::Limits) -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        format!(
            "the file is larger than {} MiB, the most this server takes (attachment_max_mb): \
             nothing was stored. Put a large file where the others can get it and send a link",
            limits.max_file / MIB
        ),
    )
}

/// Everything that can be said about an upload before its body is read.
fn check_upload(
    app: &App,
    me: &Member,
    chat: String,
    uri: &Uri,
    headers: &HeaderMap,
) -> Result<Upload, ApiError> {
    let chat = new_chat_name(chat)?;
    require_chat_access(me, &chat)?;
    let p: UploadParams = query_params(uri)?;
    let limits = &app.attachments;
    if limits.max_file == 0 {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "this server takes no files (attachment_max_mb = 0): send a link instead",
        ));
    }
    let raw_name = p
        .name
        .filter(|name| !name.is_empty() && name.len() <= attachment::MAX_RAW_NAME)
        .ok_or_else(|| {
            ApiError::bad_request(format!(
                "name: the name of the file, from 1 to {} bytes",
                attachment::MAX_RAW_NAME
            ))
        })?;
    let text_bytes = optional_number(
        "text_bytes",
        p.text_bytes.as_deref(),
        0,
        db::MAX_BODY as u64,
    )?
    .unwrap_or(0);
    let most = limits.max_file + text_bytes;
    // The length is there unless the client sends the body in chunks.
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|length| length > most) {
        return Err(file_too_large(limits));
    }
    Ok(Upload {
        chat,
        name: attachment::safe_name(&raw_name),
        text_bytes: text_bytes as usize,
        most,
        to: p.to,
        kind: message_kind(p.kind.unwrap_or_else(|| "message".to_owned()))?,
        reply_to: optional_id("reply_to", p.reply_to.as_deref())?,
        ack: optional_id("ack", p.ack.as_deref())?,
        session_id: header_value(headers, "x-session-id", 128)?,
        idempotency_key: header_value(headers, "idempotency-key", 200)?,
        format: Format::parse(p.format.as_deref())?,
    })
}

/// The next piece of a request body; `None` at its end.
async fn next_piece(body: &mut Body) -> Option<Result<Bytes, axum::Error>> {
    loop {
        let frame = std::future::poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)).await?;
        match frame.map(|frame| frame.into_data()) {
            Ok(Ok(piece)) => return Some(Ok(piece)),
            // Trailers.
            Ok(Err(_)) => continue,
            Err(e) => return Some(Err(e)),
        }
    }
}

/// Why a body was not taken.
enum NotRead {
    TooLarge,
    Broken,
}

/// The whole body, if it has at most `most` bytes.
async fn read_body(body: &mut Body, most: u64) -> Result<Vec<u8>, NotRead> {
    let mut data = Vec::new();
    while let Some(piece) = next_piece(body).await {
        let piece = piece.map_err(|_| NotRead::Broken)?;
        if data.len() as u64 + piece.len() as u64 > most {
            return Err(NotRead::TooLarge);
        }
        data.extend_from_slice(&piece);
    }
    Ok(data)
}

/// Reads the rest of a refused upload and throws it away, so that its client
/// gets the answer: a client that is still sending when the connection is
/// closed can lose it. One that asked whether to send the body at all
/// (`Expect: 100-continue`, as curl does for a large one) has not sent it, and
/// is not asked to. Bounded in size and in time.
async fn discard(body: &mut Body, headers: &HeaderMap, limit: Duration) {
    if headers.contains_key(EXPECT) {
        return;
    }
    let read = async {
        let mut left = DISCARD;
        while let Some(Ok(piece)) = next_piece(body).await {
            left = left.saturating_sub(piece.len() as u64);
            if left == 0 {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(limit, read).await;
}

/// `POST /c/{chat}/attachments?name=NAME`: a message with a file. The body
/// is the file; with `text_bytes=N` its first N bytes are the text of the
/// message and the rest is the file. Without a text the message says which
/// file it brings. The other parameters and headers are those of a message
/// without a file (`send`), and so is the answer, with the file added.
///
/// The message and the file are one: both are stored or neither, and a
/// repeat with the same `Idempotency-Key` stores nothing.
///
/// The text goes in the body and not in a parameter because the address of a
/// request ends up in the logs of proxies, and because it is as long as any
/// text of a message.
pub(super) async fn upload(
    State(app): State<App>,
    Caller(me): Caller,
    Path(chat): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    mut body: Body,
) -> Result<Response, ApiError> {
    let up = match check_upload(&app, &me, chat, &uri, &headers) {
        Ok(up) => up,
        Err(e) => {
            discard(&mut body, &headers, app.body_timeout).await;
            return Err(e);
        }
    };
    let turn = match app.uploads.turn(&me.name, app.body_timeout).await {
        Ok(turn) => turn,
        Err(e) => {
            discard(&mut body, &headers, app.body_timeout).await;
            return Err(e);
        }
    };
    let limit = app.body_timeout + Duration::from_secs(up.most / SLOWEST_UPLOAD);
    let mut data = match tokio::time::timeout(limit, read_body(&mut body, up.most)).await {
        Ok(Ok(data)) => data,
        Ok(Err(NotRead::TooLarge)) => {
            // Nothing of it is in memory any more.
            drop(turn);
            discard(&mut body, &headers, app.body_timeout).await;
            return Err(file_too_large(&app.attachments));
        }
        Ok(Err(NotRead::Broken)) => {
            return Err(ApiError::bad_request("could not read the request body"));
        }
        Err(_) => {
            return Err(ApiError::new(
                StatusCode::REQUEST_TIMEOUT,
                "the request body did not arrive in time",
            ));
        }
    };
    // The body may have taken a while: the participant may be gone by now, or
    // may no longer use this chat.
    let me = app.current(&me).ok_or_else(unknown_token)?;
    require_chat_access(&me, &up.chat)?;
    if data.len() < up.text_bytes {
        return Err(ApiError::bad_request(format!(
            "text_bytes: the body has {} bytes, fewer than the text alone",
            data.len()
        )));
    }
    let text = if up.text_bytes == 0 {
        format!("Attached: {}", up.name)
    } else {
        let file = data.split_off(up.text_bytes);
        let text = String::from_utf8(std::mem::replace(&mut data, file)).map_err(|_| {
            ApiError::bad_request("the text of the message (text_bytes) must be in UTF-8")
        })?;
        if text.trim().is_empty() {
            return Err(ApiError::bad_request("empty message"));
        }
        text
    };
    if data.is_empty() {
        return Err(ApiError::bad_request("the file is empty: nothing was sent"));
    }
    // Hashing a large file takes a while on a small machine: not on a thread
    // that serves the other connections. The turn goes along with the bytes,
    // here and to the database: neither ends with this request.
    let hashed = tokio::task::spawn_blocking(move || (sha256_hex(&data), data, turn)).await;
    let (sha256, data, turn) = hashed.map_err(|e| {
        tracing::error!(error = %e, "could not hash an attachment");
        ApiError::unavailable("temporary error, try again later")
    })?;
    let chat = up.chat;
    let msg = NewMessage {
        chat: chat.clone(),
        sender: me.name.clone(),
        session_id: up.session_id,
        recipient_known: up.to.as_deref().is_none_or(|to| app.known(to)),
        recipient: up.to,
        kind: up.kind,
        reply_to: up.reply_to,
        body: text,
        idempotency_key: up.idempotency_key,
        ack: up.ack,
        attachment: Some(NewAttachment {
            name: up.name,
            sha256,
            data,
            total_limit: app.attachments.total,
            sender_limit: app.attachments.total_of_one,
        }),
        storage: app.storage.clone(),
    };
    let notify = app.notifier();
    let counters = app.counters.clone();
    let with_ack = msg.ack.is_some();
    let name = chat.clone();
    let (id, repeat, files) = app
        .db
        .call(move |conn| {
            let posted = db::post(conn, msg);
            // The bytes are gone with the message, stored or refused.
            drop(turn);
            let (id, repeat) = match posted? {
                PostOutcome::Created(id) => {
                    counters.sent(with_ack);
                    notify();
                    (id, false)
                }
                PostOutcome::Repeat(id) => (id, true),
            };
            Ok((id, repeat, db::attachments_of(conn, &name, id)?))
        })
        .await?;
    let status = if repeat {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok(match up.format {
        Format::Json => json_response(
            status,
            json!({ "id": id, "attachment": files.first() }).to_string(),
        ),
        Format::Text => text_response_with(status, text::attached(&chat, id, repeat, &files)),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListParams {
    limit: Option<String>,
    before: Option<String>,
    format: Option<String>,
}

/// `GET /c/{chat}/attachments`: the files of a chat, newest first, `limit` of
/// them (50 at most and by default); `before` takes the ID of the last file
/// of a page and gives the next one. Reads only.
pub(super) async fn list(
    State(app): State<App>,
    Caller(me): Caller,
    Path(chat): Path<String>,
    Params(p): Params<ListParams>,
) -> Result<Response, ApiError> {
    let chat = chat_name(chat)?;
    require_chat_access(&me, &chat)?;
    let limit = check_limit(p.limit.as_deref())?;
    let before = optional_id("before", p.before.as_deref())?;
    let format = Format::parse(p.format.as_deref())?;
    let name = chat.clone();
    let (list, more) = app
        .db
        .call(move |conn| db::attachments(conn, &name, before, limit))
        .await?;
    Ok(match format {
        Format::Json => json_response(
            StatusCode::OK,
            json!({ "attachments": list, "has_more": more }).to_string(),
        ),
        Format::Text => text_response(text::attachments(&chat, &list, more)),
    })
}

/// The read of the next part of a file.
type NextPart = dyn Future<Output = std::io::Result<Vec<u8>>> + Send;

/// The body of a download: the file, a part at a time (see
/// `db::ATTACHMENT_PART`). The next part is read only when the connection has
/// taken the one before, so a slow client costs the memory of one part.
struct FileBody {
    db: Db,
    turn: Arc<Turn>,
    id: i64,
    /// A part that was read and not sent yet.
    part: Option<Vec<u8>>,
    /// Bytes sent, and bytes still to send.
    sent: u64,
    left: u64,
    reading: Option<Pin<Box<NextPart>>>,
}

/// A part of a file on its way to the client. The last one can wait for the
/// client long after the body has ended, so the turn goes with the bytes.
struct SentPart {
    data: Vec<u8>,
    _turn: Arc<Turn>,
}

impl AsRef<[u8]> for SentPart {
    fn as_ref(&self) -> &[u8] {
        &self.data
    }
}

impl hyper::body::Body for FileBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, std::io::Error>>> {
        let this = self.get_mut();
        loop {
            if this.left == 0 {
                return Poll::Ready(None);
            }
            if let Some(part) = this.part.take() {
                let n = part.len() as u64;
                // Neither can happen to a row that is never changed; the
                // length was promised, so such an answer is cut off.
                if n == 0 || n > this.left {
                    return Poll::Ready(Some(Err(std::io::Error::other(
                        "an attachment has another size than was recorded",
                    ))));
                }
                this.sent += n;
                this.left -= n;
                return Poll::Ready(Some(Ok(hyper::body::Frame::data(Bytes::from_owner(
                    SentPart {
                        data: part,
                        _turn: this.turn.clone(),
                    },
                )))));
            }
            let (db, id, sent) = (&this.db, this.id, this.sent);
            let reading = this.reading.get_or_insert_with(|| {
                let db = db.clone();
                Box::pin(async move {
                    db.call(move |conn| db::attachment_part(conn, id, sent))
                        .await
                        .map_err(|e| {
                            tracing::warn!(error = e.message, "a download stopped half-way");
                            std::io::Error::other(e.message)
                        })?
                        .ok_or_else(|| {
                            // The chat was deleted or the file expired
                            // meanwhile: nothing has failed.
                            tracing::info!(
                                attachment = id,
                                "a file was removed during its download"
                            );
                            std::io::Error::other("the file was removed meanwhile")
                        })
                })
            });
            match reading.as_mut().poll(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(read) => {
                    this.reading = None;
                    match read {
                        Ok(part) => this.part = Some(part),
                        // The answer has begun: the connection is cut, and
                        // the client sees fewer bytes than were promised.
                        Err(e) => {
                            this.left = 0;
                            return Poll::Ready(Some(Err(e)));
                        }
                    }
                }
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        hyper::body::SizeHint::with_exact(self.left)
    }
}

/// `GET /c/{chat}/attachments/{id}`: the bytes of a file.
///
/// Whoever sent it chose what is in it, and a browser must do nothing with it
/// but save it: always `attachment`, a type that says nothing about the
/// content, `nosniff` (every answer has it, see `log_request`), and a policy
/// that allows nothing if a browser showed it all the same. `X-WireRoost-Sha256`
/// is what the server recorded when the file came.
pub(super) async fn download(
    State(app): State<App>,
    Caller(me): Caller,
    Path((chat, id)): Path<(String, String)>,
    Params(_): Params<NoParams>,
) -> Result<Response, ApiError> {
    let chat = chat_name(chat)?;
    require_chat_access(&me, &chat)?;
    let id = message_id("id", &id)?;
    let turn = app.downloads.turn(&me.name, app.body_timeout).await?;
    // It may have taken a while, see `upload`.
    let me = app.current(&me).ok_or_else(unknown_token)?;
    require_chat_access(&me, &chat)?;
    let (file, part) = app
        .db
        .call(move |conn| db::attachment(conn, &chat, id))
        .await?;
    let size = file.size.max(0) as u64;
    let mut resp = Body::new(FileBody {
        db: app.db.clone(),
        turn: Arc::new(turn),
        id,
        part: Some(part),
        sent: 0,
        left: size,
        reading: None,
    })
    .into_response();
    let headers = resp.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(CONTENT_LENGTH, HeaderValue::from(size));
    let disposition = HeaderValue::from_str(&attachment::content_disposition(&file.name))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    headers.insert(CONTENT_DISPOSITION, disposition);
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(sha256) = HeaderValue::from_str(&file.sha256) {
        headers.insert(HEADER_SHA256, sha256);
    }
    Ok(resp)
}

/// How often files are looked through for those that are too old.
const EXPIRY_CHECK: Duration = Duration::from_secs(3600);

/// How many files one job of the database thread removes: other requests are
/// served between the jobs.
const EXPIRY_BATCH: usize = 32;

impl AppState {
    /// Removes the files that are older than `attachment_max_age_days` allows,
    /// by the clock of the server. Nothing without that setting. A failure
    /// (a full disk) is logged, and the next look tries again.
    pub(super) async fn expire_attachments(&self) {
        let days = self.attachments.max_age_days;
        if days == 0 {
            return;
        }
        let oldest = now_unix().saturating_sub(days as i64 * 86_400);
        let before = format_ts(oldest);
        let mut removed = 0;
        loop {
            let before = before.clone();
            let done = self
                .db
                .call(move |conn| db::expire_attachments(conn, &before, EXPIRY_BATCH))
                .await;
            match done {
                Ok(n) => removed += n,
                Err(e) => {
                    tracing::warn!(
                        error = e.message,
                        "could not remove old attachments, the server will retry later"
                    );
                    break;
                }
            }
            if done.is_ok_and(|n| n < EXPIRY_BATCH) {
                break;
            }
        }
        if removed > 0 {
            tracing::info!(
                removed,
                "removed attachments older than attachment_max_age_days"
            );
        }
    }
}

/// Removes old files now and then every hour, for as long as the server runs.
/// Holds neither the state nor the database while it waits, so it does not
/// keep a server that stops from closing the database.
pub async fn keep_expiring(app: std::sync::Weak<AppState>) {
    loop {
        match app.upgrade() {
            Some(app) => app.expire_attachments().await,
            None => return,
        }
        tokio::time::sleep(EXPIRY_CHECK).await;
    }
}
