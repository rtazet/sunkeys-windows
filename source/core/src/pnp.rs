//! PnP lookups: find a USB device by VID:PID and the root hub it hangs under.

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_IDW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_Get_Parent, CM_Locate_DevNodeW,
    CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};

use crate::usbpcap::{symlink_to_instance, Hub};
use crate::{wide, wstr, Error};

/// A present USB device that matched VID:PID.
#[derive(Clone, Debug)]
pub struct Found {
    pub instance_id: String,
    /// The device itself first, then its parents up to the root of the PnP tree.
    pub chain: Vec<String>,
    /// Instance ID of the USB root hub in the chain (`USB\ROOT_HUB30\...`), if there is one.
    pub root_hub: Option<String>,
}

impl Found {
    /// The USBPcap hub number this device is under, if the root hub matches one of `hubs`.
    pub fn hub_number(&self, hubs: &[Hub]) -> Option<u32> {
        let root = self.root_hub.as_deref()?;
        hubs.iter().find(|h| symlink_to_instance(&h.symlink).eq_ignore_ascii_case(root)).map(|h| h.number)
    }
}

/// Instance IDs of all present devices under the USB enumerator.
fn usb_instance_ids() -> Result<Vec<String>, Error> {
    let filter = wide("USB");
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len: u32 = 0;
    let cr = unsafe { CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) };
    if cr != CR_SUCCESS {
        return Err(Error::Msg(format!("listing USB devices failed (CONFIGRET {cr})")));
    }
    let mut buf = vec![0u16; len as usize];
    let cr = unsafe { CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, flags) };
    if cr != CR_SUCCESS {
        return Err(Error::Msg(format!("listing USB devices failed (CONFIGRET {cr})")));
    }
    Ok(buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect())
}

/// Chain from a device up to the root of the PnP tree (the device itself included).
fn parent_chain(id: &str) -> Result<Vec<String>, Error> {
    let w = wide(id);
    let mut node: u32 = 0;
    let cr = unsafe { CM_Locate_DevNodeW(&mut node, w.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
    if cr != CR_SUCCESS {
        return Err(Error::Msg(format!("locating device {id} failed (CONFIGRET {cr})")));
    }
    let mut chain = vec![id.to_string()];
    loop {
        let mut parent: u32 = 0;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            break;
        }
        node = parent;
        let mut b = [0u16; 512];
        if unsafe { CM_Get_Device_IDW(node, b.as_mut_ptr(), b.len() as u32, 0) } != CR_SUCCESS {
            break;
        }
        chain.push(wstr(&b));
    }
    Ok(chain)
}

/// Split `0430:00a2` into `("0430", "00a2")`.
pub fn parse_vid_pid(s: &str) -> Result<(&str, &str), Error> {
    match s.trim().split_once(':') {
        Some((v, p)) if !v.is_empty() && !p.is_empty() => Ok((v, p)),
        _ => Err(Error::Msg(format!("expected VID:PID, for example 0430:00a2, got '{s}'"))),
    }
}

/// All present USB devices with this VID:PID (empty when the device is not connected).
pub fn find_devices(vid_pid: &str) -> Result<Vec<Found>, Error> {
    let (vid, pid) = parse_vid_pid(vid_pid)?;
    let prefix = format!(r"USB\VID_{vid}&PID_{pid}").to_uppercase();
    let mut result = Vec::new();
    for id in usb_instance_ids()?.into_iter().filter(|i| i.to_uppercase().starts_with(&prefix)) {
        let chain = parent_chain(&id)?;
        let root_hub = chain.iter().find(|c| c.to_uppercase().starts_with(r"USB\ROOT_HUB")).cloned();
        result.push(Found { instance_id: id, chain, root_hub });
    }
    Ok(result)
}

/// All present USB devices matching any of the `VID:PID` entries.
pub fn find_any(vid_pids: &[String]) -> Result<Vec<Found>, Error> {
    let mut all = Vec::new();
    for vp in vid_pids {
        all.extend(find_devices(vp)?);
    }
    Ok(all)
}

/// `VID:PID` (lower case) of every present USB device with this vendor ID that hangs under
/// the given USBPcap hub. Interface nodes (`...&MI_xx`) are skipped.
pub fn vid_pids_under_hub(vid: &str, hub: &Hub) -> Result<Vec<String>, Error> {
    let prefix = format!(r"USB\VID_{vid}&PID_").to_uppercase();
    let root = symlink_to_instance(&hub.symlink);
    let mut out: Vec<String> = Vec::new();
    for id in usb_instance_ids()? {
        let up = id.to_uppercase();
        if !up.starts_with(&prefix) || up.contains("&MI_") {
            continue;
        }
        let chain = parent_chain(&id)?;
        if !chain.iter().any(|c| c.eq_ignore_ascii_case(&root)) {
            continue;
        }
        let pid = &up[prefix.len()..prefix.len() + up[prefix.len()..].find('\\').unwrap_or(up.len() - prefix.len())];
        let vp = format!("{}:{}", vid.to_lowercase(), pid.to_lowercase());
        if !out.contains(&vp) {
            out.push(vp);
        }
    }
    Ok(out)
}
