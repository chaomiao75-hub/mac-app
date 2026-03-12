use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use encoding_rs::GBK;
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::{imageops, Rgba, RgbaImage};
use qrcode::{Color, QrCode};
use rayon::prelude::*;
use rayon::{ThreadPool, ThreadPoolBuilder};
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::ZipArchive;

const CANVAS_WIDTH: u32 = 2953;
const CANVAS_HEIGHT: u32 = 2953;
const PADDING_Y_RATIO: f32 = 0.06;
const ICON_RATIO: f32 = 0.2;
const QUIET_ZONE_MODULES: u32 = 4;
const BATCH_SIZE: usize = 1000;
const MAX_EXPORT_THREADS: usize = 8;

thread_local! {
    static CANVAS_BUF: RefCell<Option<RgbaImage>> = const { RefCell::new(None) };
}

#[derive(Clone, Serialize)]
struct QrProgress {
    file_index: usize,
    completed: usize,
    total: usize,
    success_count: usize,
}

#[derive(Clone, Serialize)]
struct ZipTxtFile {
    archive_index: usize,
    name: String,
    total: usize,
}

#[derive(Clone, Serialize)]
struct ExportSummary {
    total_success: usize,
    failed_files: usize,
    total_files: usize,
}

#[derive(Clone, Serialize)]
struct FileStatusEvent {
    file_index: usize,
    total: usize,
    success_count: usize,
}

#[derive(Clone, Deserialize)]
struct ExportTask {
    archive_index: usize,
    name: String,
    total: usize,
}

struct RenderConfig {
    padding_x: u32,
    padding_y: u32,
    qr_size: u32,
    icon_image: Option<RgbaImage>,
}

impl RenderConfig {
    fn from_icon(icon_bytes: Option<Vec<u8>>) -> Result<Self, String> {
        let padding_y = (CANVAS_HEIGHT as f32 * PADDING_Y_RATIO).round() as u32;
        let qr_size = CANVAS_HEIGHT - padding_y * 2;
        let padding_x = (CANVAS_WIDTH - qr_size) / 2;

        let icon_image = match icon_bytes {
            Some(bytes) if !bytes.is_empty() => {
                let loaded = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
                let icon_size = (qr_size as f32 * ICON_RATIO).round() as u32;
                Some(
                    loaded
                        .resize_exact(icon_size, icon_size, imageops::FilterType::Lanczos3)
                        .into_rgba8(),
                )
            }
            _ => None,
        };

        Ok(Self {
            padding_x,
            padding_y,
            qr_size,
            icon_image,
        })
    }
}

#[tauri::command]
async fn inspect_zip(zip_path: String) -> Result<Vec<ZipTxtFile>, String> {
    let mut archive = open_zip_archive(&zip_path)?;
    let mut files = Vec::new();

    for archive_index in 0..archive.len() {
        let entry = archive.by_index(archive_index).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }

        let decoded_name = decode_zip_name(entry.name_raw());
        if !decoded_name.to_ascii_lowercase().ends_with(".txt") {
            continue;
        }

        let total = count_non_empty_lines(entry)?;
        if total == 0 {
            continue;
        }

        files.push(ZipTxtFile {
            archive_index,
            name: display_name(&decoded_name),
            total,
        });
    }

    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

#[tauri::command]
async fn export_zip_qrs(
    app: AppHandle,
    zip_path: String,
    output_dir: String,
    files: Vec<ExportTask>,
    icon_bytes: Option<Vec<u8>>,
) -> Result<ExportSummary, String> {
    let render_config = RenderConfig::from_icon(icon_bytes)?;
    let thread_pool = build_export_pool()?;
    let output_root = PathBuf::from(output_dir);
    std::fs::create_dir_all(&output_root).map_err(|e| e.to_string())?;

    let mut archive = open_zip_archive(&zip_path)?;
    let mut total_success = 0usize;
    let mut failed_files = 0usize;

    for (file_index, task) in files.iter().enumerate() {
        let _ = app.emit(
            "qr-file-start",
            FileStatusEvent {
                file_index,
                total: task.total,
                success_count: 0,
            },
        );

        let base_name = strip_extension(&task.name);
        let dir_path = output_root.join(&base_name);

        let file_success = match export_single_entry(
            &app,
            &thread_pool,
            &mut archive,
            file_index,
            task,
            &dir_path,
            &base_name,
            &render_config,
        ) {
            Ok(success_count) => success_count,
            Err(err) => {
                eprintln!("Error exporting {}: {}", task.name, err);
                0
            }
        };

        total_success += file_success;
        if file_success != task.total {
            failed_files += 1;
        }

        let _ = app.emit(
            "qr-file-finished",
            FileStatusEvent {
                file_index,
                total: task.total,
                success_count: file_success,
            },
        );
    }

    Ok(ExportSummary {
        total_success,
        failed_files,
        total_files: files.len(),
    })
}

fn export_single_entry(
    app: &AppHandle,
    thread_pool: &ThreadPool,
    archive: &mut ZipArchive<File>,
    file_index: usize,
    task: &ExportTask,
    dir_path: &Path,
    base_name: &str,
    render_config: &RenderConfig,
) -> Result<usize, String> {
    std::fs::create_dir_all(dir_path).map_err(|e| e.to_string())?;
    let entry = archive
        .by_index(task.archive_index)
        .map_err(|e| e.to_string())?;

    let completed = AtomicUsize::new(0);
    let success_count = AtomicUsize::new(0);
    let emit_interval = 1.max(task.total / 100);
    let mut batch = Vec::with_capacity(BATCH_SIZE);

    for_each_non_empty_line(entry, |global_index, url| {
        batch.push((global_index, url));
        if batch.len() >= BATCH_SIZE {
            process_batch(
                app,
                thread_pool,
                file_index,
                task.total,
                emit_interval,
                &completed,
                &success_count,
                dir_path,
                base_name,
                render_config,
                &batch,
            );
            batch.clear();
        }
        Ok(())
    })?;

    if !batch.is_empty() {
        process_batch(
            app,
            thread_pool,
            file_index,
            task.total,
            emit_interval,
            &completed,
            &success_count,
            dir_path,
            base_name,
            render_config,
            &batch,
        );
    }

    let final_success = success_count.load(Ordering::Relaxed);
    let _ = app.emit(
        "qr-progress",
        QrProgress {
            file_index,
            completed: task.total,
            total: task.total,
            success_count: final_success,
        },
    );

    Ok(final_success)
}

fn process_batch(
    app: &AppHandle,
    thread_pool: &ThreadPool,
    file_index: usize,
    total: usize,
    emit_interval: usize,
    completed: &AtomicUsize,
    success_count: &AtomicUsize,
    dir_path: &Path,
    base_name: &str,
    render_config: &RenderConfig,
    batch: &[(usize, String)],
) {
    let app_handle = app.clone();

    thread_pool.install(|| {
        batch.par_iter().for_each(|(global_index, url)| {
            let file_name = format!("{}_{}.png", base_name, global_index + 1);
            let file_path = dir_path.join(file_name);

            if let Err(err) = render_qr_to_file(url, &file_path, render_config) {
                eprintln!("Error generating QR for {}: {}", url, err);
            } else {
                success_count.fetch_add(1, Ordering::Relaxed);
            }

            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
            if done % emit_interval == 0 || done == total {
                let _ = app_handle.emit(
                    "qr-progress",
                    QrProgress {
                        file_index,
                        completed: done,
                        total,
                        success_count: success_count.load(Ordering::Relaxed),
                    },
                );
            }
        });
    });
}

fn render_qr_to_file(
    url: &str,
    file_path: &Path,
    render_config: &RenderConfig,
) -> Result<(), String> {
    CANVAS_BUF.with(|cell| -> Result<(), String> {
        let mut slot = cell.borrow_mut();
        let canvas = slot.get_or_insert_with(|| {
            RgbaImage::from_pixel(CANVAS_WIDTH, CANVAS_HEIGHT, Rgba([255, 255, 255, 255]))
        });

        canvas.as_mut().fill(255);

        let code = QrCode::new(url).map_err(|e| e.to_string())?;
        draw_qr_modules(
            canvas,
            &code,
            render_config.padding_x,
            render_config.padding_y,
            render_config.qr_size,
        );

        if let Some(icon) = &render_config.icon_image {
            let icon_x = (CANVAS_WIDTH - icon.width()) / 2;
            let icon_y = (CANVAS_HEIGHT - icon.height()) / 2;
            imageops::overlay(canvas, icon, icon_x as i64, icon_y as i64);
        }

        let file = File::create(file_path).map_err(|e| e.to_string())?;
        let writer = BufWriter::new(file);
        let encoder =
            PngEncoder::new_with_quality(writer, CompressionType::Fast, PngFilterType::Sub);
        canvas
            .write_with_encoder(encoder)
            .map_err(|e| e.to_string())?;

        Ok(())
    })
}

fn draw_qr_modules(canvas: &mut RgbaImage, code: &QrCode, left: u32, top: u32, target_size: u32) {
    let module_count = code.width() as u32;
    let width_in_modules = module_count + QUIET_ZONE_MODULES * 2;
    let module_size = div_ceil(target_size, width_in_modules).max(1);
    let colors = code.to_colors();
    let canvas_width = canvas.width() as usize;
    let canvas_height = canvas.height() as usize;
    let raw = canvas.as_mut();

    for y in 0..module_count as usize {
        let row_offset = y * module_count as usize;
        for x in 0..module_count as usize {
            if colors[row_offset + x] != Color::Dark {
                continue;
            }

            let px = left + (x as u32 + QUIET_ZONE_MODULES) * module_size;
            let py = top + (y as u32 + QUIET_ZONE_MODULES) * module_size;
            paint_rect_black(
                raw,
                canvas_width,
                canvas_height,
                px as usize,
                py as usize,
                module_size as usize,
                module_size as usize,
            );
        }
    }
}

fn paint_rect_black(
    raw: &mut [u8],
    canvas_width: usize,
    canvas_height: usize,
    left: usize,
    top: usize,
    width: usize,
    height: usize,
) {
    let right = (left + width).min(canvas_width);
    let bottom = (top + height).min(canvas_height);

    for y in top..bottom {
        let row_start = y * canvas_width * 4;
        for x in left..right {
            let pixel_start = row_start + x * 4;
            raw[pixel_start] = 0;
            raw[pixel_start + 1] = 0;
            raw[pixel_start + 2] = 0;
            raw[pixel_start + 3] = 255;
        }
    }
}

fn build_export_pool() -> Result<ThreadPool, String> {
    let available = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let threads = available.min(MAX_EXPORT_THREADS).max(1);
    ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| e.to_string())
}

fn count_non_empty_lines<R: Read>(reader: R) -> Result<usize, String> {
    let mut total = 0usize;
    for_each_non_empty_line(reader, |_, _| {
        total += 1;
        Ok(())
    })?;
    Ok(total)
}

fn for_each_non_empty_line<R: Read, F>(reader: R, mut callback: F) -> Result<(), String>
where
    F: FnMut(usize, String) -> Result<(), String>,
{
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    let mut index = 0usize;

    loop {
        line.clear();
        let bytes_read = reader
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if bytes_read == 0 {
            break;
        }

        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }

        let value = String::from_utf8_lossy(&line);
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }

        callback(index, trimmed.to_owned())?;
        index += 1;
    }

    Ok(())
}

fn open_zip_archive(zip_path: &str) -> Result<ZipArchive<File>, String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    ZipArchive::new(file).map_err(|e| e.to_string())
}

fn decode_zip_name(raw_name: &[u8]) -> String {
    match std::str::from_utf8(raw_name) {
        Ok(name) => name.to_owned(),
        Err(_) => {
            let (decoded, _, _) = GBK.decode(raw_name);
            decoded.into_owned()
        }
    }
}

fn display_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

fn strip_extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((base, _)) if !base.is_empty() => base.to_owned(),
        _ => name.to_owned(),
    }
}

fn div_ceil(value: u32, divisor: u32) -> u32 {
    (value + divisor - 1) / divisor
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![inspect_zip, export_zip_qrs])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
