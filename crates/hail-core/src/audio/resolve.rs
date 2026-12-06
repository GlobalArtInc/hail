use super::{AudioDeviceId, AudioRole, DeviceChoice, DeviceList, RouteTarget};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub(crate) target: RouteTarget,
    pub(crate) active: Option<AudioDeviceId>,
    pub(crate) fallback: bool,
}

impl Resolved {
    pub(crate) fn system_default(
        role: AudioRole,
        list: Option<&DeviceList>,
        fallback: bool,
    ) -> Resolved {
        Resolved {
            target: RouteTarget::SystemDefault,
            active: list.and_then(|list| list.default_device(role)).cloned(),
            fallback,
        }
    }
}

pub(crate) fn resolve(
    role: AudioRole,
    choice: &DeviceChoice,
    list: Option<&DeviceList>,
) -> Resolved {
    match choice {
        DeviceChoice::Device(id) => match list.and_then(|list| list.find(id, role)) {
            Some(device) => Resolved {
                target: RouteTarget::Device {
                    name: device.name.clone(),
                },
                active: Some(device.id.clone()),
                fallback: false,
            },
            None => Resolved::system_default(role, list, true),
        },
        DeviceChoice::SystemDefault => Resolved::system_default(role, list, false),
    }
}
