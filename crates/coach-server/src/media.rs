//! Progress photos and clips. Files are content-addressed under the media directory as
//! `<first 2 hex>/<sha256>.<ext>`. Removing a row only sets `deleted_at`; nothing in this
//! module deletes a stored file. JPEG metadata is stripped on upload; video metadata is
//! stored as uploaded for now.

use std::{
    fmt::Write as _,
    fs,
    io::{SeekFrom, Write as _},
    path::{Path as FsPath, PathBuf},
    sync::Arc,
};

use axum::{
    Json, RequestExt, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use drizzle::core::{
    asc, desc,
    expr::{eq, is_null},
};
use drizzle::error::DrizzleError;
use futures_util::StreamExt;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::clock;
use crate::storage::{
    CoachDb, DbResult, InsertProgressMedia, Schema, SelectProgressMedia, StorageError, Tx,
    UpdateProgressMedia, now, nullable, set_nullable, vanished,
};

type Reply = (StatusCode, &'static str);

const PHOTO_MAX_BYTES: u64 = 50 * 1024 * 1024;
const CLIP_MAX_BYTES: u64 = 1024 * 1024 * 1024;
const INCOMING: &str = "incoming";

#[derive(Clone)]
struct Media {
    db: CoachDb,
    dir: Arc<PathBuf>,
}

impl Media {
    fn content_path(&self, sha256: &str, format: Format) -> PathBuf {
        self.dir
            .join(&sha256[..2])
            .join(format!("{sha256}.{}", format.ext()))
    }
}

pub fn routes(db: CoachDb, dir: PathBuf) -> Result<Router, StorageError> {
    let incoming = dir.join(INCOMING);
    fs::create_dir_all(&incoming)?;
    // Partial uploads left by a crash never became media; finished files are never touched.
    for entry in fs::read_dir(&incoming)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "part") {
            let _ = fs::remove_file(path);
        }
    }
    let limit = usize::try_from(CLIP_MAX_BYTES)?;
    Ok(Router::new()
        .route(
            "/",
            post(upload).layer(DefaultBodyLimit::max(limit)).get(list),
        )
        .route("/{id}", patch(update).delete(remove))
        .route("/{id}/file", get(file))
        .route("/{id}/restore", post(restore))
        .with_state(Media {
            db,
            dir: Arc::new(dir),
        }))
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Media storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your media. Try again.",
    )
}

fn invalid(message: &'static str) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message)
}

const NOT_FOUND: Reply = (StatusCode::NOT_FOUND, "Unknown photo or clip.");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Photo,
    Clip,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Clip => "clip",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "photo" => Some(Self::Photo),
            "clip" => Some(Self::Clip),
            _ => None,
        }
    }

    fn max_bytes(self) -> u64 {
        match self {
            Self::Photo => PHOTO_MAX_BYTES,
            Self::Clip => CLIP_MAX_BYTES,
        }
    }

    fn too_large(self) -> Reply {
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            match self {
                Self::Photo => "Photos can be up to 50 MB.",
                Self::Clip => "Clips can be up to 1 GB.",
            },
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Jpeg,
    Png,
    Webp,
    Heic,
    Mp4,
    QuickTime,
    Webm,
}

impl Format {
    const ALL: [Self; 7] = [
        Self::Jpeg,
        Self::Png,
        Self::Webp,
        Self::Heic,
        Self::Mp4,
        Self::QuickTime,
        Self::Webm,
    ];

    fn from_mime(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.mime() == value)
    }

    fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
            Self::Heic => "image/heic",
            Self::Mp4 => "video/mp4",
            Self::QuickTime => "video/quicktime",
            Self::Webm => "video/webm",
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Heic => "heic",
            Self::Mp4 => "mp4",
            Self::QuickTime => "mov",
            Self::Webm => "webm",
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Jpeg | Self::Png | Self::Webp | Self::Heic => Kind::Photo,
            Self::Mp4 | Self::QuickTime | Self::Webm => Kind::Clip,
        }
    }

    /// Checks the leading bytes so a file can't be stored, and later served, as a type it isn't.
    fn matches(self, head: &[u8]) -> bool {
        let box_type = head.get(4..8).unwrap_or_default();
        match self {
            Self::Jpeg => head.starts_with(&[0xFF, 0xD8, 0xFF]),
            Self::Png => head.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Webp => head.starts_with(b"RIFF") && head.get(8..12) == Some(&b"WEBP"[..]),
            Self::Heic | Self::Mp4 => box_type == b"ftyp",
            Self::QuickTime => [
                b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip", b"pnot",
            ]
            .iter()
            .any(|atom| box_type == &atom[..]),
            Self::Webm => head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    kind: Kind,
    mime: String,
    bytes: u64,
    sha256: String,
    taken_on: Option<String>,
    label: Option<String>,
    duration_ms: Option<u64>,
    created_at: String,
    deleted_at: Option<String>,
}

impl From<SelectProgressMedia> for Item {
    fn from(row: SelectProgressMedia) -> Self {
        Self {
            kind: Kind::parse(&row.kind).unwrap_or(Kind::Photo),
            bytes: row.bytes.unsigned_abs(),
            duration_ms: row.duration_ms.map(i64::unsigned_abs),
            id: row.id,
            sha256: row.sha256,
            mime: row.mime,
            taken_on: row.taken_on,
            label: row.label,
            created_at: clock::placed(&row.created_at, row.zone.as_deref()),
            deleted_at: row.deleted_at,
        }
    }
}

fn find_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectProgressMedia>> {
    tx.select(())
        .from(s.progress_media)
        .r#where(eq(s.progress_media.id, id))
        .get()
}

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<Item>> {
    Ok(find_row(tx, s, id)?.map(Item::from))
}
fn valid_request_id(value: &str) -> bool {
    (8..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_date(value: &str) -> bool {
    value.len() == 10 && value.parse::<jiff::civil::Date>().is_ok()
}

fn clean_label(value: &str) -> Result<Option<String>, Reply> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.chars().count() > 120 || value.chars().any(char::is_control) {
        return Err(invalid("Shorten the label."));
    }
    Ok(Some(value.to_owned()))
}

/// Header values are ASCII, so clients percent-encode UTF-8 labels.
fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex(digest: &[u8]) -> String {
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn text_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn header_value(text: String) -> HeaderValue {
    HeaderValue::try_from(text).unwrap_or_else(|_| unreachable!("media header values are ASCII"))
}

// ---- Reads ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    kind: Option<Kind>,
    #[serde(default)]
    include_deleted: bool,
}

async fn list(
    State(media): State<Media>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Item>>, Reply> {
    media
        .db
        .read(move |tx, s| {
            let media = s.progress_media;
            let rows: Vec<SelectProgressMedia> = tx
                .select(())
                .from(media)
                .r#where((
                    query.kind.map(|kind| eq(media.kind, kind.as_str())),
                    (!query.include_deleted).then(|| is_null(media.deleted_at)),
                ))
                .order_by((desc(media.created_at), desc(media.id)))
                .all()?;
            Ok(rows.into_iter().map(Item::from).collect::<Vec<_>>())
        })
        .await
        .map(Json)
        .map_err(unavailable)
}

enum Range {
    Full,
    Part(u64, u64),
    Unsatisfiable,
}

/// Single `bytes=` ranges only; anything else is served whole, as RFC 9110 allows.
fn parse_range(value: Option<&str>, len: u64) -> Range {
    let Some(spec) = value.and_then(|value| value.trim().strip_prefix("bytes=")) else {
        return Range::Full;
    };
    let Some((start, end)) = spec.trim().split_once('-') else {
        return Range::Full;
    };
    if spec.contains(',') {
        return Range::Full;
    }
    let (start, end) = (start.trim(), end.trim());
    if start.is_empty() {
        return match end.parse::<u64>() {
            Ok(0) => Range::Unsatisfiable,
            Ok(_) if len == 0 => Range::Unsatisfiable,
            Ok(suffix) => Range::Part(len.saturating_sub(suffix), len - 1),
            Err(_) => Range::Full,
        };
    }
    let Ok(start) = start.parse::<u64>() else {
        return Range::Full;
    };
    let end = if end.is_empty() {
        len.saturating_sub(1)
    } else {
        match end.parse::<u64>() {
            Ok(end) if end >= start => end.min(len.saturating_sub(1)),
            _ => return Range::Full,
        }
    };
    if start >= len {
        Range::Unsatisfiable
    } else {
        Range::Part(start, end)
    }
}

fn read_stream(
    file: tokio::fs::File,
    len: u64,
) -> impl futures_util::Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    futures_util::stream::unfold(
        Some((file.take(len), vec![0; 64 * 1024])),
        |state| async move {
            let (mut reader, mut buffer) = state?;
            match reader.read(&mut buffer).await {
                Ok(0) => None,
                Ok(read) => Some((
                    Ok(Bytes::copy_from_slice(&buffer[..read])),
                    Some((reader, buffer)),
                )),
                Err(error) => Some((Err(error), None)),
            }
        },
    )
}

async fn file(
    State(media): State<Media>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Reply> {
    let item = media
        .db
        .read(move |tx, s| find(tx, s, &id))
        .await
        .map_err(unavailable)?
        .ok_or(NOT_FOUND)?;
    let format = Format::from_mime(&item.mime).ok_or(NOT_FOUND)?;
    let etag = format!("\"{}\"", item.sha256);
    let mut response_headers = HeaderMap::new();
    response_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    response_headers.insert(header::ETAG, header_value(etag.clone()));
    if text_header(&headers, "if-none-match").is_some_and(|value| {
        value == "*"
            || value
                .split(',')
                .any(|tag| tag.trim().trim_start_matches("W/") == etag)
    }) {
        return Ok((StatusCode::NOT_MODIFIED, response_headers).into_response());
    }

    let path = media.content_path(&item.sha256, format);
    let mut file = tokio::fs::File::open(&path).await.map_err(|error| {
        eprintln!("Media file {} unreadable: {error}", path.display());
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Couldn't read that file. Try again.",
        )
    })?;
    let len = file
        .metadata()
        .await
        .map_err(|error| unavailable(error.into()))?
        .len();
    response_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(format.mime()),
    );
    response_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    let (status, start, count) = match parse_range(text_header(&headers, "range"), len) {
        Range::Full => (StatusCode::OK, 0, len),
        Range::Part(start, end) => {
            response_headers.insert(
                header::CONTENT_RANGE,
                header_value(format!("bytes {start}-{end}/{len}")),
            );
            (StatusCode::PARTIAL_CONTENT, start, end - start + 1)
        }
        Range::Unsatisfiable => {
            response_headers.insert(
                header::CONTENT_RANGE,
                header_value(format!("bytes */{len}")),
            );
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, response_headers).into_response());
        }
    };
    if start > 0 {
        file.seek(SeekFrom::Start(start))
            .await
            .map_err(|error| unavailable(error.into()))?;
    }
    response_headers.insert(header::CONTENT_LENGTH, HeaderValue::from(count));
    Ok((
        status,
        response_headers,
        Body::from_stream(read_stream(file, count)),
    )
        .into_response())
}

// ---- Upload ----

/// A partial upload under `<dir>/incoming`, removed on drop unless it was moved into place.
struct Incoming(PathBuf);

impl Drop for Incoming {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct Received {
    incoming: Incoming,
    sha256: String,
    bytes: u64,
}

fn is_length_limit(error: &axum::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = source {
        if error.is::<http_body_util::LengthLimitError>() {
            return true;
        }
        source = error.source();
    }
    false
}

async fn receive(media: &Media, body: Body, format: Format) -> Result<Received, Reply> {
    let kind = format.kind();
    let incoming = Incoming(
        media
            .dir
            .join(INCOMING)
            .join(format!("{}.part", uuid::Uuid::new_v4())),
    );
    let io = |error: std::io::Error| unavailable(error.into());
    let mut file = tokio::fs::File::create(&incoming.0).await.map_err(io)?;
    let mut hasher = Sha256::new();
    let mut bytes: u64 = 0;
    let mut head = Vec::with_capacity(16);
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| {
            if is_length_limit(&error) {
                kind.too_large()
            } else {
                (
                    StatusCode::BAD_REQUEST,
                    "The upload was interrupted. Try again.",
                )
            }
        })?;
        bytes += chunk.len() as u64;
        if bytes > kind.max_bytes() {
            return Err(kind.too_large());
        }
        if head.len() < 16 {
            let take = (16 - head.len()).min(chunk.len());
            head.extend_from_slice(&chunk[..take]);
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(io)?;
    }
    file.flush().await.map_err(io)?;
    file.sync_all().await.map_err(io)?;
    drop(file);
    if bytes == 0 {
        return Err(invalid("Choose a file."));
    }
    if !format.matches(&head) {
        return Err(invalid("That file doesn't match its type."));
    }
    let mut received = Received {
        incoming,
        sha256: hex(&hasher.finalize()),
        bytes,
    };
    if format == Format::Jpeg {
        let path = received.incoming.0.clone();
        let stripped = tokio::task::spawn_blocking(move || -> Result<_, StorageError> {
            let Some(clean) = strip_jpeg(&fs::read(&path)?) else {
                return Ok(None);
            };
            let mut file = fs::File::create(&path)?;
            file.write_all(&clean)?;
            file.sync_all()?;
            Ok(Some((hex(&Sha256::digest(&clean)), clean.len() as u64)))
        })
        .await
        .map_err(|error| unavailable(error.into()))?
        .map_err(unavailable)?
        .ok_or(invalid("Couldn't read that photo. Try JPEG or PNG."))?;
        (received.sha256, received.bytes) = stripped;
    }
    Ok(received)
}

fn place(incoming: &FsPath, target: &FsPath) -> std::io::Result<()> {
    if target.exists() {
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(incoming, target)
}

enum Stored {
    Created(Item),
    Existing(Item),
    Conflict,
}

async fn upload(State(media): State<Media>, request: Request) -> Result<Response, Reply> {
    let headers = request.headers();
    let mime = text_header(headers, "content-type")
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let format = Format::from_mime(&mime).ok_or((
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "Use JPEG, PNG, WebP or HEIC photos, or MP4, MOV or WebM clips.",
    ))?;
    let kind = text_header(headers, "x-media-kind")
        .and_then(Kind::parse)
        .filter(|kind| *kind == format.kind())
        .ok_or(invalid("That file doesn't match where you added it."))?;
    let request_id = text_header(headers, "x-request-id")
        .filter(|value| valid_request_id(value))
        .ok_or(invalid("Reload and try again."))?
        .to_owned();
    let taken_on = match text_header(headers, "x-taken-on") {
        Some(value) if valid_date(value) => Some(value.to_owned()),
        Some(_) => return Err(invalid("Check the date.")),
        None => None,
    };
    let label = match text_header(headers, "x-label") {
        Some(value) => clean_label(&percent_decode(value).ok_or(invalid("Shorten the label."))?)?,
        None => None,
    };
    let duration_ms = match (kind, text_header(headers, "x-duration-ms")) {
        (Kind::Clip, Some(value)) => Some(
            value
                .parse::<u32>()
                .map_err(|_| invalid("Check the clip length."))?,
        ),
        _ => None,
    };
    if text_header(headers, "content-length")
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|length| length > kind.max_bytes())
    {
        return Err(kind.too_large());
    }

    let received = receive(&media, request.into_limited_body(), format).await?;
    let target = media.content_path(&received.sha256, format);
    let stored = media
        .db
        .write(move |tx, s| {
            let Received {
                incoming,
                sha256,
                bytes,
            } = received;
            let media = s.progress_media;
            let receipt: Option<SelectProgressMedia> = tx
                .select(())
                .from(media)
                .r#where(eq(media.request_id, &request_id))
                .get()?;
            if let Some(receipt) = receipt {
                if receipt.kind != kind.as_str() || receipt.sha256 != sha256 {
                    return Ok(Stored::Conflict);
                }
                return Ok(Stored::Existing(receipt.into()));
            }
            let duplicate: Option<SelectProgressMedia> = tx
                .select(())
                .from(media)
                .r#where((
                    eq(media.kind, kind.as_str()),
                    eq(media.sha256, &sha256),
                    eq(media.mime, format.mime()),
                    is_null(media.deleted_at),
                ))
                .order_by(asc(media.created_at))
                .limit(1)
                .get()?;
            if let Some(duplicate) = duplicate {
                return Ok(Stored::Existing(duplicate.into()));
            }
            place(&incoming.0, &target).map_err(|error| {
                DrizzleError::Other(format!("storing the upload: {error}").into())
            })?;
            let id = uuid::Uuid::new_v4().to_string();
            let bytes = i64::try_from(bytes)
                .map_err(|error| DrizzleError::Other(format!("upload size: {error}").into()))?;
            tx.insert(media)
                .values([InsertProgressMedia::new(
                    &id,
                    &request_id,
                    kind.as_str(),
                    &sha256,
                    format.mime(),
                    bytes,
                )
                .with_taken_on(nullable(taken_on))
                .with_label(nullable(label))
                .with_duration_ms(nullable(duration_ms.map(i64::from)))
                .with_zone(clock::zone_name())])
                .execute()?;
            let item = find(tx, s, &id)?.ok_or_else(|| vanished("the new upload"))?;
            Ok(Stored::Created(item))
        })
        .await
        .map_err(unavailable)?;
    match stored {
        Stored::Created(item) => Ok((StatusCode::CREATED, Json(item)).into_response()),
        Stored::Existing(item) => Ok(Json(item).into_response()),
        Stored::Conflict => Err((
            StatusCode::CONFLICT,
            "This upload was already saved with a different file. Reload to add another.",
        )),
    }
}

// ---- Commands ----

/// Distinguishes a field set to `null` from one that was left out.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Changes {
    #[serde(default, deserialize_with = "present")]
    taken_on: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    label: Option<Option<String>>,
}

async fn update(
    State(media): State<Media>,
    Path(id): Path<String>,
    Json(changes): Json<Changes>,
) -> Result<Json<Item>, Reply> {
    let taken_on = match changes.taken_on {
        Some(Some(value)) if !value.trim().is_empty() => {
            let value = value.trim().to_owned();
            if !valid_date(&value) {
                return Err(invalid("Check the date."));
            }
            Some(Some(value))
        }
        Some(_) => Some(None),
        None => None,
    };
    let label = match changes.label {
        Some(Some(value)) => Some(clean_label(&value)?),
        Some(None) => Some(None),
        None => None,
    };
    media
        .db
        .write(move |tx, s| {
            let Some(row) = find_row(tx, s, &id)? else {
                return Ok(None);
            };
            let media = s.progress_media;
            tx.update(media)
                .set(
                    UpdateProgressMedia::default()
                        .with_taken_on(set_nullable(taken_on.unwrap_or(row.taken_on)))
                        .with_label(set_nullable(label.unwrap_or(row.label))),
                )
                .r#where(eq(media.id, &id))
                .execute()?;
            find(tx, s, &id)
        })
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or(NOT_FOUND)
}

async fn set_deleted(media: Media, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    let changed = media
        .db
        .write(move |tx, s| {
            let Some(row) = find_row(tx, s, &id)? else {
                return Ok(false);
            };
            // Removing again keeps the first removal time.
            let deleted_at = deleted.then(|| row.deleted_at.unwrap_or_else(now));
            let media = s.progress_media;
            tx.update(media)
                .set(UpdateProgressMedia::default().with_deleted_at(set_nullable(deleted_at)))
                .r#where(eq(media.id, &id))
                .execute()?;
            Ok(true)
        })
        .await
        .map_err(unavailable)?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(NOT_FOUND)
    }
}

async fn remove(State(media): State<Media>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(media, id, true).await
}

async fn restore(State(media): State<Media>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(media, id, false).await
}

// ---- JPEG metadata ----

/// Rewrites a JPEG without EXIF/XMP (APP1), IPTC (APP13), comments, multi-picture data or
/// anything after the end-of-image marker. Image data is copied byte for byte. A non-default
/// EXIF orientation is kept in a minimal EXIF block so photos uploaded without browser
/// re-encoding still display upright. Returns `None` for data that isn't a readable JPEG.
fn strip_jpeg(data: &[u8]) -> Option<Vec<u8>> {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut body = Vec::with_capacity(data.len());
    let mut orientation = None;
    let mut i = 2;
    loop {
        if *data.get(i)? != 0xFF {
            return None;
        }
        while *data.get(i + 1)? == 0xFF {
            i += 1;
        }
        let marker = data[i + 1];
        i += 2;
        match marker {
            0xD9 => {
                body.extend_from_slice(&[0xFF, 0xD9]);
                break;
            }
            0x01 | 0xD0..=0xD7 => {
                body.extend_from_slice(&[0xFF, marker]);
                continue;
            }
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes([*data.get(i)?, *data.get(i + 1)?]));
        let segment = data.get(i..i + len).filter(|_| len >= 2)?;
        let payload = &segment[2..];
        let keep = match marker {
            0xE1 => {
                orientation = orientation.or_else(|| exif_orientation(payload));
                false
            }
            0xE2 => !payload.starts_with(b"MPF\0"),
            0xED | 0xFE => false,
            _ => true,
        };
        if keep {
            body.extend_from_slice(&[0xFF, marker]);
            body.extend_from_slice(segment);
        }
        i += len;
        if marker == 0xDA {
            // Entropy-coded data runs to the next marker that isn't byte stuffing or a restart.
            let start = i;
            loop {
                let Some(offset) = data.get(i..)?.iter().position(|&b| b == 0xFF) else {
                    i = data.len();
                    break;
                };
                i += offset;
                match data.get(i + 1) {
                    Some(0x00 | 0xD0..=0xD7) => i += 2,
                    Some(0xFF) => i += 1,
                    _ => break,
                }
            }
            body.extend_from_slice(&data[start..i]);
            if i >= data.len() {
                break;
            }
        }
    }
    let mut out = Vec::with_capacity(body.len() + 40);
    out.extend_from_slice(&[0xFF, 0xD8]);
    if let Some(orientation) = orientation {
        out.extend_from_slice(&orientation_segment(orientation));
    }
    out.extend_from_slice(&body);
    Some(out)
}

fn exif_orientation(payload: &[u8]) -> Option<u16> {
    let tiff = payload.strip_prefix(b"Exif\0\0")?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |at: usize| {
        let bytes = [*tiff.get(at)?, *tiff.get(at + 1)?];
        Some(if big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    };
    let u32_at = |at: usize| {
        let bytes: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    let ifd = usize::try_from(u32_at(4)?).ok()?;
    (0..usize::from(u16_at(ifd)?))
        .map(|entry| ifd + 2 + entry * 12)
        .find(|&entry| u16_at(entry) == Some(0x0112) && u16_at(entry + 2) == Some(3))
        .and_then(|entry| u16_at(entry + 8))
        .filter(|value| (2..=8).contains(value))
}

fn orientation_segment(orientation: u16) -> Vec<u8> {
    let mut segment = vec![0xFF, 0xE1, 0x00, 0x22];
    segment.extend_from_slice(b"Exif\0\0MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01");
    segment.extend_from_slice(&orientation.to_be_bytes());
    segment.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    segment
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};

    use tokio::net::{TcpListener, TcpStream};

    use super::*;

    struct Answer {
        status: u16,
        head: String,
        body: Vec<u8>,
    }

    impl Answer {
        fn header(&self, name: &str) -> Option<&str> {
            self.head.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case(name).then(|| value.trim())
            })
        }

        fn json(&self) -> serde_json::Value {
            serde_json::from_slice(&self.body).unwrap()
        }
    }

    async fn serve(name: &str) -> (SocketAddr, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "coach-media-{name}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        let db = CoachDb::open(&root.join("coach.sqlite3")).unwrap();
        let app = Router::new().nest("/v1/media", routes(db, root.join("media")).unwrap());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (addr, root)
    }

    async fn send(
        addr: SocketAddr,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Answer {
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nhost: coach\r\nconnection: close\r\ncontent-length: {}\r\n",
            body.len()
        );
        for (name, value) in headers {
            let _ = write!(request, "{name}: {value}\r\n");
        }
        request.push_str("\r\n");
        exchange(addr, request.as_bytes(), body).await
    }

    async fn exchange(addr: SocketAddr, head: &[u8], body: &[u8]) -> Answer {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(head).await.unwrap();
        stream.write_all(body).await.unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.unwrap();
        let split = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        let head = String::from_utf8(response[..split].to_vec()).unwrap();
        let status = head[9..12].parse().unwrap();
        Answer {
            status,
            head,
            body: response[split + 4..].to_vec(),
        }
    }

    fn png(seed: u8) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend((0..64).map(|i| i ^ seed));
        bytes
    }

    async fn upload_photo(addr: SocketAddr, request_id: &str, body: &[u8]) -> Answer {
        send(
            addr,
            "POST",
            "/v1/media",
            &[
                ("content-type", "image/png"),
                ("x-media-kind", "photo"),
                ("x-request-id", request_id),
                ("x-taken-on", "2026-11-02"),
            ],
            body,
        )
        .await
    }

    fn stored_files(root: &FsPath) -> Vec<PathBuf> {
        fs::read_dir(root.join("media"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| !path.ends_with(INCOMING))
            .flat_map(|dir| {
                fs::read_dir(dir)
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
            })
            .collect()
    }

    #[tokio::test]
    async fn photos_round_trip_through_soft_delete_and_restore() {
        let (addr, root) = serve("round-trip").await;
        let photo = png(1);
        let created = upload_photo(addr, "photo-request-1", &photo).await;
        assert_eq!(created.status, 201);
        let item = created.json();
        let id = item["id"].as_str().unwrap().to_owned();
        assert_eq!(item["kind"], "photo");
        assert_eq!(item["mime"], "image/png");
        assert_eq!(item["takenOn"], "2026-11-02");
        assert_eq!(item["bytes"], photo.len());

        let listed = send(addr, "GET", "/v1/media?kind=photo", &[], b"").await;
        assert_eq!(listed.json().as_array().unwrap().len(), 1);
        let clips = send(addr, "GET", "/v1/media?kind=clip", &[], b"").await;
        assert!(clips.json().as_array().unwrap().is_empty());

        let file_path = format!("/v1/media/{id}/file");
        let file = send(addr, "GET", &file_path, &[], b"").await;
        assert_eq!(file.status, 200);
        assert_eq!(file.body, photo);
        assert_eq!(file.header("content-type"), Some("image/png"));
        assert_eq!(
            file.header("cache-control"),
            Some("private, max-age=31536000, immutable")
        );
        let len = photo.len().to_string();
        assert_eq!(file.header("content-length"), Some(len.as_str()));

        let part = send(addr, "GET", &file_path, &[("range", "bytes=2-5")], b"").await;
        assert_eq!(part.status, 206);
        assert_eq!(part.body, &photo[2..=5]);
        assert_eq!(
            part.header("content-range"),
            Some(format!("bytes 2-5/{len}").as_str())
        );
        let tail = send(addr, "GET", &file_path, &[("range", "bytes=-4")], b"").await;
        assert_eq!(tail.body, &photo[photo.len() - 4..]);
        let beyond = send(addr, "GET", &file_path, &[("range", "bytes=999-")], b"").await;
        assert_eq!(beyond.status, 416);
        let etag = file.header("etag").unwrap().to_owned();
        let cached = send(addr, "GET", &file_path, &[("if-none-match", &etag)], b"").await;
        assert_eq!(cached.status, 304);

        let patched = send(
            addr,
            "PATCH",
            &format!("/v1/media/{id}"),
            &[("content-type", "application/json")],
            br#"{"takenOn":"2026-11-03","label":"Front"}"#,
        )
        .await;
        assert_eq!(patched.status, 200);
        assert_eq!(patched.json()["takenOn"], "2026-11-03");
        assert_eq!(patched.json()["label"], "Front");

        let removed = send(addr, "DELETE", &format!("/v1/media/{id}"), &[], b"").await;
        assert_eq!(removed.status, 204);
        let listed = send(addr, "GET", "/v1/media?kind=photo", &[], b"").await;
        assert!(listed.json().as_array().unwrap().is_empty());
        let all = send(addr, "GET", "/v1/media?includeDeleted=true", &[], b"").await;
        assert!(all.json()[0]["deletedAt"].is_string());
        assert_eq!(stored_files(&root).len(), 1, "removing keeps the file");

        let restored = send(addr, "POST", &format!("/v1/media/{id}/restore"), &[], b"").await;
        assert_eq!(restored.status, 204);
        let listed = send(addr, "GET", "/v1/media", &[], b"").await;
        assert_eq!(listed.json()[0]["id"], id.as_str());
        assert!(listed.json()[0]["deletedAt"].is_null());

        let missing = send(addr, "DELETE", "/v1/media/nope", &[], b"").await;
        assert_eq!(missing.status, 404);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn uploads_are_idempotent_and_deduplicated() {
        let (addr, root) = serve("idempotent").await;
        let first = upload_photo(addr, "photo-request-1", &png(1)).await;
        assert_eq!(first.status, 201);
        let retry = upload_photo(addr, "photo-request-1", &png(1)).await;
        assert_eq!(retry.status, 200, "a retry returns the saved row");
        assert_eq!(retry.json()["id"], first.json()["id"]);

        let changed = upload_photo(addr, "photo-request-1", &png(2)).await;
        assert_eq!(changed.status, 409);

        let again = upload_photo(addr, "photo-request-2", &png(1)).await;
        assert_eq!(again.status, 200, "the same photo isn't stored twice");
        assert_eq!(again.json()["id"], first.json()["id"]);

        let other = upload_photo(addr, "photo-request-3", &png(3)).await;
        assert_eq!(other.status, 201);
        let listed = send(addr, "GET", "/v1/media?kind=photo", &[], b"").await;
        let listed = listed.json();
        assert_eq!(listed.as_array().unwrap().len(), 2);
        assert_eq!(listed[0]["id"], other.json()["id"], "newest first");

        let files = stored_files(&root);
        assert_eq!(files.len(), 2);
        let sha = first.json()["sha256"].as_str().unwrap().to_owned();
        assert!(
            files
                .iter()
                .any(|path| path.ends_with(FsPath::new(&sha[..2]).join(format!("{sha}.png"))))
        );
        let incoming = fs::read_dir(root.join("media").join(INCOMING)).unwrap();
        assert_eq!(incoming.count(), 0, "no partial uploads are left behind");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rejects_unsupported_or_mismatched_files() {
        let (addr, root) = serve("invalid").await;
        let upload = |mime: &'static str, kind: &'static str, body: Vec<u8>| async move {
            send(
                addr,
                "POST",
                "/v1/media",
                &[
                    ("content-type", mime),
                    ("x-media-kind", kind),
                    ("x-request-id", "request-0001"),
                ],
                &body,
            )
            .await
            .status
        };
        assert_eq!(upload("text/html", "photo", b"<html>".to_vec()).await, 415);
        assert_eq!(upload("video/mp4", "photo", png(1)).await, 422);
        assert_eq!(upload("image/jpeg", "photo", png(1)).await, 422);
        assert_eq!(upload("image/png", "photo", Vec::new()).await, 422);
        // Declared too large: rejected before any of the body is read.
        let declared = exchange(
            addr,
            format!(
                "POST /v1/media HTTP/1.1\r\nhost: coach\r\nconnection: close\r\ncontent-type: image/png\r\nx-media-kind: photo\r\nx-request-id: request-0002\r\ncontent-length: {}\r\n\r\n",
                PHOTO_MAX_BYTES + 1
            )
            .as_bytes(),
            b"",
        )
        .await;
        assert_eq!(declared.status, 413);

        let mut clip = vec![0, 0, 0, 24];
        clip.extend_from_slice(b"ftypisom");
        clip.extend_from_slice(&[7; 32]);
        let saved = send(
            addr,
            "POST",
            "/v1/media",
            &[
                ("content-type", "video/mp4"),
                ("x-media-kind", "clip"),
                ("x-request-id", "request-0003"),
                ("x-duration-ms", "12500"),
                ("x-label", "Squat%20%E2%80%94%20side"),
            ],
            &clip,
        )
        .await;
        assert_eq!(saved.status, 201);
        assert_eq!(saved.json()["durationMs"], 12500);
        assert_eq!(saved.json()["label"], "Squat — side");
        let listed = send(addr, "GET", "/v1/media", &[], b"").await;
        assert_eq!(listed.json().as_array().unwrap().len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn streamed_uploads_stop_at_the_size_limit() {
        let root = std::env::temp_dir().join(format!(
            "coach-media-limit-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        let media = Media {
            db: CoachDb::open(&root.join("coach.sqlite3")).unwrap(),
            dir: Arc::new(root.join("media")),
        };
        fs::create_dir_all(media.dir.join(INCOMING)).unwrap();
        let chunks = (0..=50).map(|_| Ok::<_, std::io::Error>(vec![0x89; 1024 * 1024]));
        let body = Body::from_stream(futures_util::stream::iter(chunks));
        let error = receive(&media, body, Format::Png).await.err().unwrap();
        assert_eq!(error.0, StatusCode::PAYLOAD_TOO_LARGE);
        let incoming = fs::read_dir(media.dir.join(INCOMING)).unwrap();
        assert_eq!(incoming.count(), 0);
        drop(media);
        let _ = fs::remove_dir_all(root);
    }

    fn jpeg(orientation: u16) -> Vec<u8> {
        let mut exif = b"Exif\0\0II\x2A\0\x08\0\0\0\x02\0".to_vec();
        exif.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0]);
        exif.extend_from_slice(&orientation.to_le_bytes());
        exif.extend_from_slice(&[0, 0]);
        exif.extend_from_slice(&[0x25, 0x88, 2, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
        exif.extend_from_slice(b"GPSSECRET");
        let mut data = vec![0xFF, 0xD8];
        data.extend_from_slice(&[0xFF, 0xE0, 0, 7]);
        data.extend_from_slice(b"JFIF\0");
        data.extend_from_slice(&[0xFF, 0xE1]);
        data.extend_from_slice(&u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
        data.extend_from_slice(&exif);
        data.extend_from_slice(&[0xFF, 0xFE, 0, 8]);
        data.extend_from_slice(b"NOTE!!");
        data.extend_from_slice(&[0xFF, 0xDB, 0, 4, 1, 2]);
        data.extend_from_slice(&[0xFF, 0xDA, 0, 4, 3, 4]);
        data.extend_from_slice(&[9, 0xFF, 0x00, 8, 0xFF, 0xD3, 7]);
        data.extend_from_slice(&[0xFF, 0xD9]);
        data.extend_from_slice(b"TRAILER");
        data
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    #[test]
    fn jpeg_metadata_is_stripped_but_orientation_and_image_data_stay() {
        let clean = strip_jpeg(&jpeg(6)).unwrap();
        assert!(!contains(&clean, b"GPSSECRET"));
        assert!(!contains(&clean, b"NOTE!!"));
        assert!(!contains(&clean, b"TRAILER"));
        assert!(contains(&clean, b"JFIF\0"));
        assert!(contains(
            &clean,
            &[9, 0xFF, 0x00, 8, 0xFF, 0xD3, 7, 0xFF, 0xD9]
        ));
        assert!(clean.ends_with(&[0xFF, 0xD9]));
        let exif = &clean[6..];
        assert_eq!(exif_orientation(&exif[..32]), Some(6));
        assert_eq!(strip_jpeg(&clean).unwrap(), clean, "stripping is stable");

        let upright = strip_jpeg(&jpeg(1)).unwrap();
        assert!(!contains(&upright, b"Exif"));
        assert_eq!(strip_jpeg(b"\xFF\xD8\x00"), None);
    }

    #[tokio::test]
    async fn stored_jpegs_have_no_metadata() {
        let (addr, root) = serve("jpeg").await;
        let saved = send(
            addr,
            "POST",
            "/v1/media",
            &[
                ("content-type", "image/jpeg"),
                ("x-media-kind", "photo"),
                ("x-request-id", "request-0001"),
            ],
            &jpeg(1),
        )
        .await;
        assert_eq!(saved.status, 201);
        let id = saved.json()["id"].as_str().unwrap().to_owned();
        let file = send(addr, "GET", &format!("/v1/media/{id}/file"), &[], b"").await;
        assert!(!contains(&file.body, b"GPSSECRET"));
        assert_eq!(
            file.body.len(),
            saved.json()["bytes"].as_u64().unwrap() as usize
        );
        let retry = send(
            addr,
            "POST",
            "/v1/media",
            &[
                ("content-type", "image/jpeg"),
                ("x-media-kind", "photo"),
                ("x-request-id", "request-0001"),
            ],
            &jpeg(1),
        )
        .await;
        assert_eq!(retry.status, 200);
        let _ = fs::remove_dir_all(root);
    }
}
