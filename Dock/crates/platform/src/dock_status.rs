//! Only the default playback endpoint and Windows' existing connectivity data.
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use windows::Networking::Connectivity::{ConnectionProfile, NetworkAdapter, NetworkConnectivityLevel as Level, NetworkInformation};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::NetworkManagement::IpHelper::{ConvertInterfaceGuidToLuid, GetIfEntry2, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, MIB_IF_ROW2};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub sound: Option<(u8, bool)>,
    pub online: Option<Network>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Access {
    Offline,
    Local,
    Limited,
    Internet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Other,
    Wired,
    Wifi(Option<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Network {
    link: Link,
    access: Access,
}

impl Network {
    pub fn wired_online() -> Self {
        Self { link: Link::Wired, access: Access::Internet }
    }
    pub fn connected(&self) -> bool {
        self.access != Access::Offline
    }
    pub fn is_wifi(&self) -> bool {
        matches!(self.link, Link::Wifi(_))
    }
    pub fn wifi(&self) -> Option<u8> {
        match self.link {
            Link::Wifi(bars) => bars,
            _ => None,
        }
    }
    pub fn wired(&self) -> bool {
        self.link == Link::Wired
    }
    pub fn label(&self) -> String {
        let link = match self.link {
            Link::Wifi(Some(bars)) => format!("Wi-Fi · 信号 {bars}/4 格"),
            Link::Wifi(None) => "Wi-Fi".to_owned(),
            Link::Wired => "有线网络".to_owned(),
            Link::Other => "网络".to_owned(),
        };
        let access = match self.access {
            Access::Offline => return "网络未连接".into(),
            Access::Local => "仅局域网",
            Access::Limited => "互联网访问受限",
            Access::Internet => "已连接互联网",
        };
        format!("{link} · {access}")
    }
}

const OFFLINE: Network = Network { link: Link::Other, access: Access::Offline };

// TAP and host-only adapters can present as Ethernet. Use the hardware flag
// for that specific interface; no adapter names, network names or scans.
fn hardware(adapter: &NetworkAdapter) -> bool {
    let Ok(id) = adapter.NetworkAdapterId() else { return false };
    let mut row = MIB_IF_ROW2::default();
    unsafe { ConvertInterfaceGuidToLuid(&id, &mut row.InterfaceLuid).is_ok() && GetIfEntry2(&mut row).is_ok() && row.InterfaceAndOperStatusFlags._bitfield & 3 == 1 }
}

fn inspect(p: &ConnectionProfile) -> Option<Network> {
    let access = match p.GetNetworkConnectivityLevel().ok()? {
        Level::InternetAccess => Access::Internet,
        Level::ConstrainedInternetAccess => Access::Limited,
        Level::LocalAccess => Access::Local,
        Level::None => return Some(OFFLINE),
        _ => return None,
    };
    let adapter = p.NetworkAdapter().ok();
    let kind = adapter.as_ref().and_then(|a| a.IanaInterfaceType().ok());
    let link = if kind == Some(IF_TYPE_IEEE80211) || p.IsWlanConnectionProfile().unwrap_or(false) {
        Link::Wifi(p.GetSignalBars().and_then(|b| b.Value()).ok().map(|n| n.min(4)))
    } else if kind == Some(IF_TYPE_ETHERNET_CSMACD) && adapter.as_ref().is_some_and(hardware) {
        Link::Wired
    } else {
        Link::Other
    };
    Some(Network { link, access })
}

// A VPN may be Windows' Internet route while its physical link is reported
// as local-only. Preserve the route's reachability, but avoid guessing the
// underlying link if two different physical connections are equally plausible.
fn resolve(primary: Option<Network>, active: impl IntoIterator<Item = Network>) -> Option<Network> {
    if primary.is_some_and(|n| n.link != Link::Other && n.connected()) {
        return primary;
    }
    let mut best = OFFLINE;
    for n in active {
        if !n.connected() || n.link == Link::Other {
            continue;
        }
        if n.access > best.access {
            best = n;
        } else if n.access == best.access && n.link != best.link {
            best.link = Link::Other;
        }
    }
    if !best.connected() {
        return primary;
    }
    best.access = best.access.max(primary.map_or(Access::Offline, |p| p.access));
    Some(best)
}

fn online() -> Option<Network> {
    let primary = match NetworkInformation::GetInternetConnectionProfile() {
        Ok(p) => inspect(&p),
        // A successful call returning a null interface means no default route.
        Err(e) if e.code().is_ok() => Some(OFFLINE),
        Err(_) => None,
    };
    if primary.is_some_and(|n| n.link != Link::Other) {
        return primary;
    }
    let Ok(profiles) = NetworkInformation::GetConnectionProfiles() else { return primary.filter(Network::connected) };
    let Ok(count) = profiles.Size() else { return primary.filter(Network::connected) };
    let mut active = Vec::new();
    let mut complete = true;
    for i in 0..count {
        match profiles.GetAt(i).ok().and_then(|p| inspect(&p)) {
            Some(n) if n.connected() => active.push(n),
            Some(_) => {}
            None => complete = false,
        }
    }
    resolve(primary.filter(|n| complete || n.connected()), active)
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
struct Commands {
    percent: Option<u8>,
    toggle: bool,
}

impl Commands {
    fn volume(&mut self, percent: u8) {
        self.percent = Some(percent.min(100));
        // A newer volume position determines mute directly, as in Smooth.
        self.toggle = false;
    }
    fn mute(&self, current: bool) -> bool {
        self.percent.map_or(current, |p| p == 0) ^ self.toggle
    }
}

fn sound(commands: Commands) -> Option<(u8, bool)> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let output = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let level = output.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()?;
        if let Some(percent) = commands.percent {
            if level.SetMasterVolumeLevelScalar(percent as f32 / 100.0, std::ptr::null()).is_ok() {
                let _ = level.SetMute(commands.mute(false), std::ptr::null());
            }
        } else if commands.toggle {
            let muted = level.GetMute().ok()?.as_bool();
            let _ = level.SetMute(commands.mute(muted), std::ptr::null());
        }
        // A driver may quantize or reject a write. Always report the readback.
        let volume = level.GetMasterVolumeLevelScalar().ok()?;
        let muted = level.GetMute().ok()?.as_bool();
        volume.is_finite().then(|| ((volume.clamp(0.0, 1.0) * 100.0).round() as u8, muted))
    }
}

struct Output {
    snapshot: Mutex<Sample>,
    send: Sender<Sample>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Output {
    fn update(&self, force: bool, apply: impl FnOnce(&mut Sample)) {
        let mut snapshot = self.snapshot.lock().unwrap();
        let old = *snapshot;
        apply(&mut snapshot);
        if (force || *snapshot != old) && self.send.send(*snapshot).is_ok() {
            drop(snapshot);
            (self.wake)();
        }
    }
}

pub struct Sampler {
    ask_sound: SyncSender<()>,
    ask_net: SyncSender<()>,
    pending: Arc<Mutex<Commands>>,
    pub updates: Receiver<Sample>,
}

impl Sampler {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (ask_sound, audio) = sync_channel(1);
        let (ask_net, network) = sync_channel(1);
        let (send, updates) = channel();
        let output = Arc::new(Output { snapshot: Mutex::new(Sample::default()), send, wake: Box::new(wake) });
        let pending = Arc::new(Mutex::new(Commands::default()));
        let commands = pending.clone();
        let speaker = output.clone();
        // A slow network provider must not delay the volume control.
        crate::util::thread("dock volume", move || {
            while audio.recv().is_ok() {
                let request = std::mem::take(&mut *commands.lock().unwrap());
                let actual = sound(request);
                speaker.update(request != Commands::default(), |s| s.sound = actual);
            }
        });
        crate::util::thread("dock network", move || {
            while network.recv().is_ok() {
                let actual = online();
                output.update(false, |s| s.online = actual);
            }
        });
        Self { ask_sound, ask_net, pending, updates }
    }

    pub fn refresh(&self) {
        let _ = self.ask_sound.try_send(());
        let _ = self.ask_net.try_send(());
    }

    // Only wakeups are coalesced. The latest position lives outside the
    // bounded queue, and no lock is held across an audio driver call.
    pub fn volume(&self, percent: u8) {
        self.pending.lock().unwrap().volume(percent);
        let _ = self.ask_sound.try_send(());
    }

    pub fn toggle_mute(&self) {
        self.pending.lock().unwrap().toggle ^= true;
        let _ = self.ask_sound.try_send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_dock_local_limited_offline_and_unknown_are_distinct() {
        let wifi = Network { link: Link::Wifi(Some(3)), access: Access::Local };
        assert_eq!(resolve(Some(OFFLINE), [wifi]), Some(wifi));
        assert!(wifi.connected() && wifi.is_wifi() && !wifi.wired());
        assert_eq!(wifi.wifi(), Some(3));
        assert!(wifi.label().contains("仅局域网"));
        let limited = Network { link: Link::Wifi(None), access: Access::Limited };
        assert!(limited.is_wifi() && limited.wifi().is_none() && limited.label().contains("受限"));
        assert!(!limited.label().contains("格"));
        assert!(!OFFLINE.connected());
        assert_eq!(resolve(None, []), None);
    }

    #[test]
    fn luma_dock_vpn_keeps_reachability_and_prefers_a_known_physical_link() {
        let vpn = Network { link: Link::Other, access: Access::Internet };
        let wifi = Network { link: Link::Wifi(Some(2)), access: Access::Local };
        let cable = Network::wired_online();
        assert_eq!(resolve(Some(vpn), [vpn, wifi]), Some(Network { access: Access::Internet, ..wifi }));
        assert_eq!(resolve(Some(vpn), [vpn, wifi, cable]), Some(cable));
        assert_eq!(resolve(Some(vpn), [cable, Network { access: Access::Internet, ..wifi }]), Some(vpn));
        assert_eq!(resolve(Some(cable), [wifi]), Some(cable));
        assert!(cable.wired() && cable.connected() && cable.label().contains("有线"));
    }

    #[test]
    fn luma_dock_drag_keeps_last_volume_even_with_a_full_queue() {
        // No worker or real endpoint is created in this test.
        let (ask_sound, audio) = sync_channel(1);
        let sampler = Sampler { ask_sound, ask_net: sync_channel(1).0, pending: Default::default(), updates: channel().1 };
        sampler.refresh();
        for level in 0..=100 {
            sampler.volume(level);
        }
        sampler.volume(37);
        sampler.toggle_mute();
        assert!(audio.try_recv().is_ok() && audio.try_recv().is_err());
        let last = std::mem::take(&mut *sampler.pending.lock().unwrap());
        assert_eq!(last.percent, Some(37));
        assert!(last.mute(false));
        sampler.toggle_mute();
        sampler.volume(255);
        let last = std::mem::take(&mut *sampler.pending.lock().unwrap());
        assert_eq!(last.percent, Some(100));
        assert!(!last.mute(true));
        sampler.volume(0);
        assert!(sampler.pending.lock().unwrap().mute(false));
    }
}
