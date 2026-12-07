use std::ffi::c_void;
use std::ptr;

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFAllocatorRef, CFTypeRef, kCFAllocatorDefault};
use core_foundation_sys::error::CFErrorRef;
use core_foundation_sys::string::CFStringRef;

use super::SERVICE;

const GROUPS_ENTITLEMENT: &str = "keychain-access-groups";
const TEAM_ID_LENGTH: usize = 10;

type SecTaskRef = *const c_void;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTaskCreateFromSelf(allocator: CFAllocatorRef) -> SecTaskRef;
    fn SecTaskCopyValueForEntitlement(
        task: SecTaskRef,
        entitlement: CFStringRef,
        error: *mut CFErrorRef,
    ) -> CFTypeRef;
}

pub(crate) fn own_access_group() -> Option<String> {
    let task = unsafe { SecTaskCreateFromSelf(kCFAllocatorDefault) };
    if task.is_null() {
        return None;
    }
    let task = unsafe { CFType::wrap_under_create_rule(task) };
    let name = CFString::from_static_string(GROUPS_ENTITLEMENT);
    let value = unsafe {
        SecTaskCopyValueForEntitlement(
            task.as_CFTypeRef(),
            name.as_concrete_TypeRef(),
            ptr::null_mut(),
        )
    };
    if value.is_null() {
        return None;
    }
    access_group_in(&unsafe { CFType::wrap_under_create_rule(value) })
}

pub(crate) fn access_group_in(value: &CFType) -> Option<String> {
    let groups = value.downcast::<CFArray>()?;
    groups
        .iter()
        .filter_map(|item| unsafe { CFType::wrap_under_get_rule(*item) }.downcast::<CFString>())
        .map(|group| group.to_string())
        .find(|group| is_app_group(group))
}

fn is_app_group(group: &str) -> bool {
    group.split_once('.').is_some_and(|(team, rest)| {
        rest == SERVICE
            && team.len() == TEAM_ID_LENGTH
            && team
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use core_foundation::boolean::CFBoolean;

    use super::*;

    fn groups(names: &[&str]) -> CFType {
        let strings: Vec<CFString> = names.iter().map(|name| CFString::new(name)).collect();
        CFArray::from_CFTypes(&strings).into_CFType()
    }

    #[test]
    fn the_group_of_this_app_and_team_is_found() {
        assert_eq!(
            access_group_in(&groups(&["ABCDE12345.dev.globalart.hail"])),
            Some("ABCDE12345.dev.globalart.hail".to_owned())
        );
        assert_eq!(
            access_group_in(&groups(&[
                "ABCDE12345.dev.globalart.other",
                "ABCDE12345.dev.globalart.hail",
            ])),
            Some("ABCDE12345.dev.globalart.hail".to_owned())
        );
    }

    #[test]
    fn other_groups_and_other_shapes_are_not_taken() {
        for names in [
            &[][..],
            &["ABCDE12345.*"][..],
            &["ABCDE12345.dev.globalart.hail.dev"][..],
            &["abcde12345.dev.globalart.hail"][..],
            &["ABCDE1234.dev.globalart.hail"][..],
            &["dev.globalart.hail"][..],
        ] {
            assert_eq!(access_group_in(&groups(names)), None, "{names:?}");
        }
        assert_eq!(
            access_group_in(&CFString::new("ABCDE12345.dev.globalart.hail").into_CFType()),
            None
        );
        assert_eq!(
            access_group_in(&CFBoolean::true_value().into_CFType()),
            None
        );
    }

    #[test]
    fn a_binary_without_the_entitlement_names_no_group() {
        assert_eq!(own_access_group(), None);
    }
}
