use super::*;
use fission::sql::{SqlStatement, SqlTransaction};

// The browser cannot read system volume. An application can provide a mixer
// for its own media, without replacing the registry containing READ below.
pub(super) struct ReadOnlyMixer;
impl fission::site::providers::VolumeHost for ReadOnlyMixer {
    fn get_level(&self, stream: VolumeStream) -> Result<VolumeLevel, VolumeError> {
        Ok(VolumeLevel {
            stream,
            level: 37,
            muted: false,
        })
    }

    fn set_level(&self, _: VolumeSetRequest) -> Result<VolumeLevel, VolumeError> {
        Err(VolumeError::unsupported("set_level"))
    }

    fn adjust_level(&self, _: VolumeAdjustRequest) -> Result<VolumeLevel, VolumeError> {
        Err(VolumeError::unsupported("adjust_level"))
    }
}

pub(super) struct StreamJob;
impl JobSpec for StreamJob {
    const NAME: &'static str = "checks.read";
    type Request = (String, DataStreamId);
    type Ok = String;
    type Err = String;
}
pub(super) const READ: JobRef<StreamJob> = JobRef::new(StreamJob::NAME);

#[cfg(target_arch = "wasm32")]
pub(super) async fn read(
    (label, stream): (String, DataStreamId),
    ctx: JobCtx,
) -> Result<String, String> {
    use futures_util::StreamExt;
    let mut stream = ctx.open_data_stream(stream).map_err(|e| e.message)?;
    let mut data = Vec::new();
    while let Some(part) = stream.next().await {
        data.extend_from_slice(&part.map_err(|e| e.message)?);
        if data.len() > 2_000_000 {
            return Err("fixture too large".into());
        }
    }
    if label == "image/jpeg" {
        if data.starts_with(&[0xff, 0xd8]) && data.ends_with(&[0xff, 0xd9]) {
            return Ok(format!("jpeg:{}", data.len()));
        }
        return Err("invalid jpeg".into());
    }
    Ok(format!("{label}:{}", String::from_utf8_lossy(&data)))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn read(_: (String, DataStreamId), _: JobCtx) -> Result<String, String> {
    Err("requires a browser".into())
}

pub(super) fn read_files(ctx: &mut Context, files: Vec<PickedFile>) {
    if files.is_empty() {
        output(ctx, "status", "cancelled");
    }
    for file in files {
        read_stream(ctx, file.name, file.stream);
    }
}

fn read_stream(ctx: &mut Context, name: String, stream: DataStreamId) {
    ctx.effects
        .app(READ, (name, stream))
        .on_ok(Response::Read.into())
        .on_err(Response::Failed.into())
        .dispatch();
}

pub(super) fn start(ctx: &mut Context, target: &str) {
    output(ctx, "status", "pending");
    let failed = Response::Failed.into();
    match target {
        "notify" => ctx
            .effects
            .notifications()
            .show(NotificationRequest {
                id: NotificationId::new("order"),
                title: "Packed".into(),
                deep_link: Some("/orders/42".into()),
                ..Default::default()
            })
            .on_ok(Response::Notified.into())
            .on_err(failed)
            .dispatch(),
        "level" => ctx
            .effects
            .volume()
            .get_level(VolumeStream::Media)
            .on_ok(Response::Volume.into())
            .on_err(failed)
            .dispatch(),
        "pick" => ctx
            .effects
            .file_system()
            .pick_open_files(PickOpenFilesRequest {
                preferred_chunk_bytes: Some(3),
                ..Default::default()
            })
            .on_ok(Response::Picked.into())
            .on_err(failed)
            .dispatch(),
        "print" => ctx
            .effects
            .print_pdf(PrintPdfRequest {
                pdf: FileWriteSource::Bytes(blank_page()),
                job_name: Some("Browser check".into()),
                ..Default::default()
            })
            .on_ok(Response::Printed.into())
            .on_err(failed)
            .dispatch(),
        "photo" => ctx
            .effects
            .camera()
            .capture_photo(CameraCaptureRequest {
                facing: CameraFacing::Front,
                resolution: Some(CameraResolution {
                    width: 320,
                    height: 240,
                }),
                ..Default::default()
            })
            .on_ok(Response::Captured.into())
            .on_err(failed)
            .dispatch(),
        "save" => ctx
            .effects
            .sql()
            .transaction(
                SqlTransaction::new()
                    .with_execute(SqlStatement::new(
                        "CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY, label TEXT)",
                    ))
                    .with_execute(
                        SqlStatement::new("INSERT OR REPLACE INTO notes VALUES(1, ?1)")
                            .bind("persisted".to_owned()),
                    ),
            )
            .on_ok(Response::Loaded.into())
            .on_err(failed)
            .dispatch(),
        "load" => ctx
            .effects
            .sql()
            .query(SqlStatement::new("SELECT label FROM notes WHERE id = 1"))
            .on_ok(Response::Loaded.into())
            .on_err(failed)
            .dispatch(),
        _ => unreachable!(),
    }
}

pub(super) fn receive(_: &mut CheckState, result: Response, ctx: &mut Context) {
    let text = match result {
        Response::Ready => {
            for name in ACTIONS {
                ctx.effects
                    .capability(
                        BROWSER_ISLAND_DOM,
                        Dom::SetDisabled {
                            target: name.into(),
                            disabled: false,
                        },
                    )
                    .dispatch();
            }
            return output(ctx, "ready", "mounted");
        }
        Response::Count(value) => {
            return output(
                ctx,
                BADGE,
                value.map_or("cleared".into(), |v| v.to_string()),
            )
        }
        Response::Picked => {
            let picked = ctx.input.capability_ok(PICK_OPEN_FILES).unwrap();
            return read_files(ctx, picked.files);
        }
        Response::Captured => {
            let photo = ctx.input.capability_ok(CAPTURE_PHOTO).unwrap();
            return read_stream(ctx, photo.content_type, photo.stream);
        }
        Response::Read => ctx.input.job_ok(READ).unwrap(),
        Response::Notified => {
            assert!(
                ctx.input
                    .capability_ok(SHOW_NOTIFICATION)
                    .unwrap()
                    .delivered
            );
            "delivered".into()
        }
        Response::Volume => ctx
            .input
            .capability_ok(GET_VOLUME_LEVEL)
            .unwrap()
            .level
            .to_string(),
        Response::Printed => format!("{:?}", ctx.input.capability_ok(PRINT_PDF).unwrap().outcome),
        Response::Loaded => match ctx.input.sql_rows() {
            Some(data) => data.rows[0].get::<String>("label").unwrap(),
            None => "committed".into(),
        },
        Response::Failed => {
            let reason = ctx
                .input
                .capability_error(PRINT_PDF)
                .map(|err| err.code)
                .or_else(|| {
                    ctx.input
                        .capability_error(CAPTURE_PHOTO)
                        .map(|err| err.message)
                })
                .or_else(|| {
                    ctx.input
                        .capability_error(PICK_OPEN_FILES)
                        .map(|err| err.message)
                })
                .or_else(|| ctx.input.sql_error().map(|err| err.message))
                .or_else(|| ctx.input.job_err(READ))
                .unwrap_or_else(|| "missing provider error".into());
            format!("error:{reason}")
        }
    };
    output(ctx, "status", text);
}

// A valid one-page PDF, built here to avoid binary fixtures and external requests.
fn blank_page() -> Vec<u8> {
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = String::new();
    for (index, body) in [
        "/Type /Catalog /Pages 2 0 R",
        "/Type /Pages /Kids [3 0 R] /Count 1",
        "/Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources <<>>",
    ]
    .iter()
    .enumerate()
    {
        offsets.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.push_str(&format!("{} 0 obj\n<< {} >>\nendobj\n", index + 1, body));
    }
    pdf.push_str(&format!("xref\n0 4\n0000000000 65535 f \n{offsets}trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", pdf.len()));
    pdf.into_bytes()
}
