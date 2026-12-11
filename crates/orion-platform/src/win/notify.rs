//! Recent notifications ("last activities") through Windows' notification
//! listener, the API Windows offers for reading toasts from other apps.
//! Windows asks the user once for permission; if it is refused the panel
//! shows a hint instead. A worker thread polls; the UI reads a snapshot.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Foundation::Size;
use windows::Storage::Streams::DataReader;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus as Access};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Debug, Clone)]
pub struct Logo {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Notif {
    pub id: u32,
    pub app: String,
    /// The sending app, to open it (`shell:AppsFolder\<aumid>`).
    pub aumid: String,
    pub title: String,
    pub body: String,
    /// Seconds since the Unix epoch.
    pub time: i64,
    pub logo: Option<Arc<Logo>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Status {
    #[default]
    Unknown,
    Allowed,
    Denied,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub status: Status,
    /// Newest first, at most `KEEP`.
    pub items: Vec<Notif>,
}

const KEEP: usize = 12;

pub fn spawn() -> Arc<Mutex<Snapshot>> {
    let snap = Arc::new(Mutex::new(Snapshot::default()));
    let out = snap.clone();
    let _ = std::thread::Builder::new().name("orion-notify".into()).spawn(move || worker(out));
    snap
}

/// Ask Windows for access (shows its consent prompt the first time). Call
/// from the UI thread once; the worker picks up the answer.
pub fn request_access() {
    match UserNotificationListener::Current().and_then(|l| l.RequestAccessAsync()) {
        Ok(_op) => tracing::info!("notification access requested"),
        Err(e) => tracing::warn!("cannot request notification access: {e}"),
    }
}

/// Remove a notification from Windows' notification centre.
pub fn dismiss(id: u32) {
    std::thread::spawn(move || {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        if let Err(e) = UserNotificationListener::Current().and_then(|l| l.RemoveNotification(id)) {
            tracing::debug!("cannot remove notification {id}: {e}");
        }
    });
}

fn worker(out: Arc<Mutex<Snapshot>>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let listener = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("notification listener unavailable: {e}");
            out.lock().unwrap().status = Status::Denied;
            return;
        }
    };
    let mut logos: HashMap<String, Option<Arc<Logo>>> = HashMap::new();
    let mut last_status = None;
    loop {
        let st = listener.GetAccessStatus().unwrap_or(Access::Unspecified);
        if last_status != Some(st) {
            tracing::info!("notification access: {st:?}");
            last_status = Some(st);
        }
        let status = match st {
            Access::Allowed => Status::Allowed,
            Access::Denied => Status::Denied,
            _ => Status::Unknown,
        };
        let mut items = Vec::new();
        if status == Status::Allowed {
            match read(&listener, &mut logos) {
                Ok(v) => items = v,
                Err(e) => tracing::debug!("reading notifications failed: {e}"),
            }
        }
        *out.lock().unwrap() = Snapshot { status, items };
        std::thread::sleep(Duration::from_millis(1500));
    }
}

fn read(l: &UserNotificationListener, logos: &mut HashMap<String, Option<Arc<Logo>>>) -> windows::core::Result<Vec<Notif>> {
    let list = l.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    let mut v: Vec<Notif> = Vec::new();
    for n in list {
        // One bad toast must not hide the others.
        if let Ok(x) = one(&n, logos) {
            v.push(x);
        }
    }
    v.sort_by(|a, b| b.time.cmp(&a.time).then(b.id.cmp(&a.id)));
    v.truncate(KEEP);
    Ok(v)
}

fn one(n: &UserNotification, logos: &mut HashMap<String, Option<Arc<Logo>>>) -> windows::core::Result<Notif> {
    let app_info = n.AppInfo()?;
    let aumid = app_info.AppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
    let info = app_info.DisplayInfo()?;
    let app = info.DisplayName()?.to_string_lossy();
    let binding = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let texts: Vec<String> = binding
        .GetTextElements()?
        .into_iter()
        .filter_map(|t| t.Text().ok().map(|s| s.to_string_lossy()))
        .filter(|s| !s.trim().is_empty())
        .collect();
    // 100 ns ticks since 1601 -> seconds since 1970.
    let time = n.CreationTime()?.universal_time / 10_000_000 - 11_644_473_600;
    let logo = logos
        .entry(app.clone())
        .or_insert_with(|| {
            let r = info.GetLogo(Size { Width: 48.0, Height: 48.0 }).ok()?;
            let stream = r.OpenReadAsync().ok()?.join().ok()?;
            let size = stream.Size().ok()? as u32;
            if size == 0 || size > 2 * 1024 * 1024 {
                return None;
            }
            let reader = DataReader::CreateDataReader(&stream).ok()?;
            reader.LoadAsync(size).ok()?.join().ok()?;
            let mut buf = vec![0u8; size as usize];
            reader.ReadBytes(&mut buf).ok()?;
            let img = image::load_from_memory(&buf).ok()?.thumbnail(48, 48).to_rgba8();
            Some(Arc::new(Logo { width: img.width(), height: img.height(), rgba: img.into_raw() }))
        })
        .clone();
    let mut it = texts.into_iter();
    let title = it.next().unwrap_or_else(|| app.clone());
    let body = it.collect::<Vec<_>>().join(" · ");
    Ok(Notif { id: n.Id()?, app, aumid, title, body, time, logo })
}
