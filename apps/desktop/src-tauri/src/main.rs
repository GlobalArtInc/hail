#[cfg(feature = "preview-keychain")]
#[used]
static PREVIEW_BUILD_MARKER: [u8; 41] = *b"dev.globalart.hail.build=preview-keychain";

fn main() {
    hail_desktop::run();
}
