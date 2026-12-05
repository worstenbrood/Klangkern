use super::{FrameKind, Update};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    error::Error,
    sync::atomic::{AtomicBool, AtomicU16, Ordering},
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        damage::{ConnectionExt as _, ReportLevel},
        xfixes::ConnectionExt as _,
        xproto::{
            ChangeWindowAttributesAux, ConnectionExt as _, EventMask, GetGeometryReply,
            ImageFormat, ImageOrder, MapState, Rectangle,
        },
    },
    rust_connection::RustConnection,
};

const MAX_WIDTH: u16 = 1920;
const MAX_HEIGHT: u16 = 1200;
const MAX_RECTS: usize = 16;
const RGBA: usize = 4;
const MAP_TIMEOUT: Duration = Duration::from_secs(2);
const MAP_POLL: Duration = Duration::from_millis(10);
const DISCONNECT_CHECK: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 250_000_000,
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

pub(super) struct Control {
    active: AtomicBool,
    baseline: AtomicBool,
    fps: AtomicU16,
}

impl Control {
    pub(super) fn new(fps: u16) -> Self {
        Self {
            active: AtomicBool::new(true),
            baseline: AtomicBool::new(false),
            fps: AtomicU16::new(fps),
        }
    }

    pub(super) fn stop(&self) {
        self.active.store(false, Ordering::Relaxed);
    }

    pub(super) fn set_rate(&self, fps: u16) {
        self.fps.store(fps, Ordering::Relaxed);
    }

    pub(super) fn request_baseline(&self) {
        self.baseline.store(true, Ordering::Relaxed);
    }

    pub(super) fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub fn take_baseline(&self) -> bool {
        self.baseline.swap(false, Ordering::Relaxed)
    }

    pub fn frame_interval(&self) -> Duration {
        Duration::from_secs(1) / u32::from(self.fps.load(Ordering::Relaxed))
    }
}

pub(super) fn run(
    display: &str,
    window: u32,
    id: u16,
    generation: u64,
    control: &Control,
    sender: &Sender<Update>,
) -> Result<()> {
    let active = || control.is_active();
    if !active() {
        return Ok(());
    }
    let (connection, screen) = x11rb::connect(Some(display))?;
    let setup = connection.setup();
    let screen = &setup.roots[screen];
    if window == screen.root {
        return Err("Configure an editor window ID, not the root display".into());
    }
    if setup.image_byte_order != ImageOrder::LSB_FIRST
        || !setup
            .pixmap_formats
            .iter()
            .any(|format| format.depth == 24 && format.bits_per_pixel == 32)
    {
        return Err("Preview requires little-endian 24-bit Xvfb with 32-bit pixels".into());
    }
    let deadline = Instant::now() + MAP_TIMEOUT;
    let attrs = loop {
        let attrs = connection.get_window_attributes(window)?.reply()?;
        if attrs.map_state == MapState::VIEWABLE {
            break attrs;
        }
        if !active() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("The editor window stayed hidden".into());
        }
        thread::sleep(MAP_POLL);
    };
    if !screen
        .allowed_depths
        .iter()
        .filter(|depth| depth.depth == 24)
        .flat_map(|depth| &depth.visuals)
        .any(|visual| {
            visual.visual_id == attrs.visual
                && visual.red_mask == 0xff0000
                && visual.green_mask == 0xff00
                && visual.blue_mask == 0xff
        })
    {
        return Err("Unsupported preview window visual".into());
    }

    connection.damage_query_version(1, 1)?.reply()?;
    connection.xfixes_query_version(2, 0)?.reply()?;
    connection
        .change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
        )?
        .check()?;
    let damage = connection.generate_id()?;
    let region = connection.generate_id()?;
    connection
        .damage_create(damage, window, ReportLevel::NON_EMPTY)?
        .check()?;
    connection.xfixes_create_region(region, &[])?.check()?;
    connection.damage_subtract(damage, 0u32, 0u32)?;
    let mut frame = Frame::new(connection.get_geometry(window)?.reply()?, id, generation)?;
    let initial = frame.bounds;
    if !capture(&connection, window, &mut frame, initial, true, sender)? {
        return Ok(());
    }

    while active() && !sender.is_closed() {
        if control.take_baseline()
            && sender
                .blocking_send(Update::Pixels {
                    id,
                    generation,
                    bytes: frame.encode(frame.bounds).into(),
                    kind: FrameKind::Baseline,
                })
                .is_err()
        {
            break;
        }
        let mut changed = false;
        for _ in 0..64 {
            match connection.poll_for_event()? {
                Some(Event::DamageNotify(event)) if event.damage == damage => changed = true,
                Some(Event::ConfigureNotify(event)) if event.window == window => changed = true,
                Some(Event::DestroyNotify(event)) if event.window == window => return Ok(()),
                Some(Event::UnmapNotify(event)) if event.window == window => return Ok(()),
                Some(_) => {}
                None => break,
            }
        }
        if !changed {
            let mut socket = [PollFd::new(connection.stream(), PollFlags::IN)];
            match poll(&mut socket, Some(&DISCONNECT_CHECK)) {
                Err(rustix::io::Errno::INTR) => continue,
                result => {
                    result?;
                }
            }
            continue;
        }
        // Coalesce bursts before fetching accumulated damage. Drawing after
        // subtraction produces another notification for the next iteration.
        thread::sleep(control.frame_interval());
        if !active() {
            break;
        }
        connection.damage_subtract(damage, 0u32, region)?;
        let changes = connection.xfixes_fetch_region(region)?;
        let geometry = connection.get_geometry(window)?;
        let changes = changes.reply()?;
        let geometry = geometry.reply()?;
        if (geometry.width, geometry.height) != (frame.bounds.width, frame.bounds.height) {
            frame = Frame::new(geometry, id, generation)?;
            let full = frame.bounds;
            if !capture(&connection, window, &mut frame, full, true, sender)? {
                break;
            }
            continue;
        }
        let rectangles = if changes.rectangles.len() > MAX_RECTS {
            std::slice::from_ref(&changes.extents)
        } else {
            &changes.rectangles
        };
        for &rect in rectangles {
            if let Some(rect) = frame.clip(rect) {
                if !capture(&connection, window, &mut frame, rect, false, sender)? {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

struct Frame {
    id: u16,
    generation: u64,
    bounds: Rectangle,
    pixels: Vec<u8>,
}

impl Frame {
    fn new(geometry: GetGeometryReply, id: u16, generation: u64) -> Result<Self> {
        let (width, height) = (geometry.width, geometry.height);
        if !(1..=MAX_WIDTH).contains(&width)
            || !(1..=MAX_HEIGHT).contains(&height)
            || geometry.depth != 24
        {
            return Err("Unsupported preview window geometry".into());
        }
        Ok(Self {
            id,
            generation,
            bounds: Rectangle {
                x: 0,
                y: 0,
                width,
                height,
            },
            pixels: vec![0; usize::from(width) * usize::from(height) * RGBA],
        })
    }

    fn clip(&self, rect: Rectangle) -> Option<Rectangle> {
        let left = i32::from(rect.x).max(0);
        let top = i32::from(rect.y).max(0);
        let right = (i32::from(rect.x) + i32::from(rect.width)).min(i32::from(self.bounds.width));
        let bottom =
            (i32::from(rect.y) + i32::from(rect.height)).min(i32::from(self.bounds.height));
        (right > left && bottom > top).then(|| Rectangle {
            x: left as i16,
            y: top as i16,
            width: (right - left) as u16,
            height: (bottom - top) as u16,
        })
    }

    fn patch(&mut self, rect: Rectangle, pixels: &[u8], initial: bool) -> Option<Vec<u8>> {
        let width = usize::from(self.bounds.width);
        let (x, y) = (rect.x as usize, rect.y as usize);
        let (w, h) = (usize::from(rect.width), usize::from(rect.height));
        let mut changed = (x + w, y + h, x, y);
        for (dy, row) in pixels.chunks_exact(w * RGBA).enumerate() {
            let offset = ((y + dy) * width + x) * RGBA;
            for (dx, (pixel, saved)) in row
                .chunks_exact(RGBA)
                .zip(self.pixels[offset..offset + row.len()].chunks_exact_mut(RGBA))
                .enumerate()
            {
                let rgba = [pixel[2], pixel[1], pixel[0], 255];
                if initial || saved != rgba {
                    saved.copy_from_slice(&rgba);
                    changed.0 = changed.0.min(x + dx);
                    changed.1 = changed.1.min(y + dy);
                    changed.2 = changed.2.max(x + dx + 1);
                    changed.3 = changed.3.max(y + dy + 1);
                }
            }
        }
        let (left, top, right, bottom) = changed;
        if right <= left || bottom <= top {
            return None;
        }
        Some(self.encode(Rectangle {
            x: left as i16,
            y: top as i16,
            width: (right - left) as u16,
            height: (bottom - top) as u16,
        }))
    }

    fn encode(&self, rect: Rectangle) -> Vec<u8> {
        let width = usize::from(self.bounds.width);
        let (left, top) = (rect.x as usize, rect.y as usize);
        let right = left + usize::from(rect.width);
        let bottom = top + usize::from(rect.height);
        let header = [
            self.id,
            self.bounds.width,
            self.bounds.height,
            rect.x as u16,
            rect.y as u16,
            rect.width,
            rect.height,
        ];
        let mut message =
            Vec::with_capacity(header.len() * 2 + (right - left) * (bottom - top) * RGBA);
        message.extend(header.into_iter().flat_map(u16::to_le_bytes));
        for row in top..bottom {
            message.extend_from_slice(
                &self.pixels[(row * width + left) * RGBA..(row * width + right) * RGBA],
            );
        }
        message
    }
}

fn capture(
    connection: &RustConnection,
    window: u32,
    frame: &mut Frame,
    rect: Rectangle,
    initial: bool,
    sender: &Sender<Update>,
) -> Result<bool> {
    let image = connection
        .get_image(
            ImageFormat::Z_PIXMAP,
            window,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            u32::MAX,
        )?
        .reply()?;
    if image.data.len() != usize::from(rect.width) * usize::from(rect.height) * RGBA {
        return Err("Unexpected X11 pixel stride".into());
    }
    Ok(frame.patch(rect, &image.data, initial).is_none_or(|patch| {
        sender
            .blocking_send(Update::Pixels {
                id: frame.id,
                generation: frame.generation,
                bytes: patch.into(),
                kind: if initial {
                    FrameKind::Full
                } else {
                    FrameKind::Delta
                },
            })
            .is_ok()
    }))
}
