#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <re.h>
#include <baresip.h>

_Static_assert(sizeof(struct tmr) == HAIL_TMR_SIZE, "struct tmr size differs from ffi.rs");
_Static_assert(offsetof(struct tmr, le) == HAIL_TMR_LE, "struct tmr le offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, llock) == HAIL_TMR_LLOCK, "struct tmr llock offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, th) == HAIL_TMR_TH, "struct tmr th offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, arg) == HAIL_TMR_ARG, "struct tmr arg offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, jfs) == HAIL_TMR_JFS, "struct tmr jfs offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, file) == HAIL_TMR_FILE, "struct tmr file offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, line) == HAIL_TMR_LINE, "struct tmr line offset differs from ffi.rs");

size_t hail_sip_tmr_layout(size_t field)
{
	switch (field) {

	case 0: return sizeof(struct tmr);
	case 1: return offsetof(struct tmr, le);
	case 2: return offsetof(struct tmr, llock);
	case 3: return offsetof(struct tmr, th);
	case 4: return offsetof(struct tmr, arg);
	case 5: return offsetof(struct tmr, jfs);
	case 6: return offsetof(struct tmr, file);
	case 7: return offsetof(struct tmr, line);
	default: return SIZE_MAX;
	}
}

void hail_sip_uuid_clear(void)
{
	conf_config()->sip.uuid[0] = '\0';
}
