#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <errno.h>
#include <unistd.h>
#include <sys/socket.h>
#ifdef __ANDROID__
#include <netinet/in.h>
#include <android/multinetwork.h>
#endif
#include <re.h>
#include <rem.h>
#include <baresip.h>

_Static_assert(sizeof(struct tmr) == HAIL_TMR_SIZE, "struct tmr size differs from ffi.rs");
_Static_assert(offsetof(struct tmr, le) == HAIL_TMR_LE, "struct tmr le offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, llock) == HAIL_TMR_LLOCK, "struct tmr llock offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, th) == HAIL_TMR_TH, "struct tmr th offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, arg) == HAIL_TMR_ARG, "struct tmr arg offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, jfs) == HAIL_TMR_JFS, "struct tmr jfs offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, file) == HAIL_TMR_FILE, "struct tmr file offset differs from ffi.rs");
_Static_assert(offsetof(struct tmr, line) == HAIL_TMR_LINE, "struct tmr line offset differs from ffi.rs");
_Static_assert(KEYCODE_REL == 0x04, "KEYCODE_REL differs from ffi.rs");
_Static_assert(DTMFMODE_RTP_EVENT == 0 && DTMFMODE_SIP_INFO == 1 && DTMFMODE_AUTO == 2, "enum dtmfmode differs from ffi.rs");
_Static_assert(SDP_INACTIVE == 0 && SDP_RECVONLY == 1 && SDP_SENDONLY == 2 && SDP_SENDRECV == 3, "enum sdp_dir differs from ffi.rs");
_Static_assert(sizeof(((struct config_audio *)0)->src_mod) == 16 && sizeof(((struct config_audio *)0)->play_mod) == 16 && sizeof(((struct config_audio *)0)->alert_mod) == 16, "audio module field size differs from ffi.rs");
_Static_assert(sizeof(((struct config_audio *)0)->src_dev) == 128 && sizeof(((struct config_audio *)0)->play_dev) == 128 && sizeof(((struct config_audio *)0)->alert_dev) == 128, "audio device field size differs from ffi.rs");
_Static_assert(sizeof(enum dtmfmode) == sizeof(int) && sizeof(enum sdp_dir) == sizeof(int), "enum size differs from c_int");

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

static bool hail_sip_unhandled(const struct sip_msg *msg, void *arg)
{
	struct sip *sip = arg;

	if (!msg->req)
		return true;

	if (!pl_strcmp(&msg->met, "CANCEL"))
		(void)sip_reply(sip, msg, 481, "Transaction Does Not Exist");
	else
		(void)sip_reply(sip, msg, 501, "Not Implemented");

	return true;
}

int hail_sip_listen_unhandled(void)
{
	struct sip *sip = uag_sip();
	int err;

	if (!sip)
		return EINVAL;

	err = sip_listen(NULL, sip, true, hail_sip_unhandled, sip);
	if (err)
		return err;

	return sip_listen(NULL, sip, false, hail_sip_unhandled, sip);
}

struct hail_sip_laddrs {
	struct network *net;
	int err;
};

static bool hail_sip_bindable(const struct sa *sa)
{
	struct sa local = *sa;
	int fd;
	bool bound;

	sa_set_port(&local, 0);
	fd = socket(sa_af(&local), SOCK_DGRAM, 0);
	if (fd < 0)
		return false;

	bound = bind(fd, &local.u.sa, local.len) == 0;
	(void)close(fd);

	return bound;
}

static bool hail_sip_add_laddr(const char *ifname, const struct sa *sa,
			       void *arg)
{
	struct hail_sip_laddrs *laddrs = arg;
	int err;

	if (!net_ifaddr_filter(laddrs->net, ifname, sa))
		return false;

	if (!hail_sip_bindable(sa))
		return false;

	err = net_add_address_ifname(laddrs->net, sa, ifname);
	if (err) {
		laddrs->err = err;
		return true;
	}

	return false;
}

int hail_sip_collect_addresses(void)
{
	struct hail_sip_laddrs laddrs = {
		.net = baresip_network(),
		.err = 0,
	};
	int err;

	if (!laddrs.net)
		return EINVAL;

	err = net_flush_addresses(laddrs.net);
	if (err)
		return err;

	err = net_if_apply(hail_sip_add_laddr, &laddrs);
	if (err)
		return err;

	return laddrs.err;
}

int hail_sip_network_reset(void)
{
	struct network *net = baresip_network();
	int err;

	if (!net || !uag_sip())
		return EINVAL;

	net_dns_refresh(net);
#ifdef __ANDROID__
	dnsc_cache_flush(net_dnsc(net));
#endif

	err = hail_sip_collect_addresses();
	if (err)
		return err;

	return uag_reset_transp(false, false);
}

#ifdef __ANDROID__
enum {
	HAIL_DNS_MAX_PENDING = 32,
	HAIL_DNS_TIMEOUT_MS  = 10000,
	HAIL_DNS_HEADER_SIZE = 12,
	HAIL_DNS_QUERY_MAX   = 512,
	HAIL_DNS_ANSWER_MAX  = 8192,
	HAIL_DNS_QR          = 0x80,
	HAIL_DNS_OPCODE      = 0x78,
	HAIL_DNS_TC          = 0x02,
	HAIL_DNS_RCODE       = 0x0f,
};

struct hail_dns {
	struct udp_sock *us;
	struct list reqs;
};

struct hail_dns_req {
	struct le le;
	struct hail_dns *dns;
	struct re_fhs *fhs;
	struct tmr tmr;
	struct sa src;
	int fd;
	size_t len;
	uint8_t msg[HAIL_DNS_QUERY_MAX];
};

static struct hail_dns *hail_dns_active;

static void hail_dns_send(struct hail_dns *dns, const struct sa *dst,
			  uint8_t *msg, size_t len)
{
	struct mbuf mb = {
		.buf  = msg,
		.size = len,
		.pos  = 0,
		.end  = len,
	};

	(void)udp_send(dns->us, dst, &mb);
}

static void hail_dns_servfail(struct hail_dns *dns, const struct sa *dst,
			      const uint8_t *query, size_t len)
{
	uint8_t msg[HAIL_DNS_QUERY_MAX];

	memcpy(msg, query, len);
	msg[2] = (msg[2] | HAIL_DNS_QR) & ~HAIL_DNS_TC;
	msg[3] = (msg[3] & ~HAIL_DNS_RCODE) | DNS_RCODE_SRV_FAIL;

	hail_dns_send(dns, dst, msg, len);
}

static void hail_dns_req_destructor(void *data)
{
	struct hail_dns_req *req = data;

	tmr_cancel(&req->tmr);
	list_unlink(&req->le);
	req->fhs = fd_close(req->fhs);
	if (req->fd >= 0)
		android_res_cancel(req->fd);
}

static void hail_dns_fail(struct hail_dns_req *req)
{
	hail_dns_servfail(req->dns, &req->src, req->msg, req->len);
	mem_deref(req);
}

static void hail_dns_timeout(void *arg)
{
	mem_deref(arg);
}

static void hail_dns_answer(int flags, void *arg)
{
	struct hail_dns_req *req = arg;
	uint8_t answer[HAIL_DNS_ANSWER_MAX];
	int rcode;
	int len;

	(void)flags;

	req->fhs = fd_close(req->fhs);
	len = android_res_nresult(req->fd, &rcode, answer, sizeof(answer));
	req->fd = -1;

	if (len < HAIL_DNS_HEADER_SIZE) {
		hail_dns_fail(req);
		return;
	}

	answer[0] = req->msg[0];
	answer[1] = req->msg[1];
	hail_dns_send(req->dns, &req->src, answer, (size_t)len);
	mem_deref(req);
}

static bool hail_dns_inflight(const struct hail_dns *dns, const struct sa *src,
			      const uint8_t *msg)
{
	struct le *le;

	LIST_FOREACH(&dns->reqs, le) {
		const struct hail_dns_req *req = le->data;

		if (sa_cmp(&req->src, src, SA_ALL) && !memcmp(req->msg, msg, 2))
			return true;
	}

	return false;
}

static void hail_dns_recv(const struct sa *src, struct mbuf *mb, void *arg)
{
	struct hail_dns *dns = arg;
	const uint8_t *msg = mbuf_buf(mb);
	size_t len = mbuf_get_left(mb);
	struct hail_dns_req *req;

	if (sa_af(src) != AF_INET || sa_in(src) != INADDR_LOOPBACK)
		return;

	if (len < HAIL_DNS_HEADER_SIZE || len > HAIL_DNS_QUERY_MAX)
		return;

	if (msg[2] & (HAIL_DNS_QR | HAIL_DNS_OPCODE))
		return;

	if (msg[4] != 0 || msg[5] != 1)
		return;

	if (hail_dns_inflight(dns, src, msg))
		return;

	if (list_count(&dns->reqs) >= HAIL_DNS_MAX_PENDING) {
		hail_dns_servfail(dns, src, msg, len);
		return;
	}

	req = mem_zalloc(sizeof(*req), hail_dns_req_destructor);
	if (!req) {
		hail_dns_servfail(dns, src, msg, len);
		return;
	}

	req->dns = dns;
	req->src = *src;
	req->fd  = -1;
	req->len = len;
	memcpy(req->msg, msg, len);
	tmr_init(&req->tmr);
	list_append(&dns->reqs, &req->le, req);

	req->fd = android_res_nsend(NETWORK_UNSPECIFIED, req->msg, req->len, 0);
	if (req->fd < 0) {
		req->fd = -1;
		hail_dns_fail(req);
		return;
	}

	if (fd_listen(&req->fhs, req->fd, FD_READ, hail_dns_answer, req)) {
		hail_dns_fail(req);
		return;
	}

	tmr_start(&req->tmr, HAIL_DNS_TIMEOUT_MS, hail_dns_timeout, req);
}

static void hail_dns_destructor(void *data)
{
	struct hail_dns *dns = data;

	list_flush(&dns->reqs);
	mem_deref(dns->us);
}

int hail_sip_dns_start(void)
{
	struct network *net = baresip_network();
	struct hail_dns *dns;
	struct sa local;
	int err;

	if (!net)
		return EINVAL;

	if (hail_dns_active)
		return EALREADY;

	dns = mem_zalloc(sizeof(*dns), hail_dns_destructor);
	if (!dns)
		return ENOMEM;

	list_init(&dns->reqs);

	err = sa_set_str(&local, "127.0.0.1", 0);
	if (err)
		goto out;

	err = udp_listen(&dns->us, &local, hail_dns_recv, dns);
	if (err)
		goto out;

	err = udp_local_get(dns->us, &local);
	if (err)
		goto out;

	err = net_use_nameserver(net, &local, 1);

 out:
	if (err)
		mem_deref(dns);
	else
		hail_dns_active = dns;

	return err;
}

void hail_sip_dns_stop(void)
{
	hail_dns_active = mem_deref(hail_dns_active);
}
#endif

enum {
	HAIL_AUDIO_MODULE_SIZE = 16,
	HAIL_AUDIO_DEVICE_SIZE = 128,
};

static int hail_sip_audio_fields(int role, char **mod, char **dev)
{
	struct config_audio *cfg = &conf_config()->audio;

	switch (role) {

	case 0:
		*mod = cfg->src_mod;
		*dev = cfg->src_dev;
		return 0;

	case 1:
		*mod = cfg->play_mod;
		*dev = cfg->play_dev;
		return 0;

	case 2:
		*mod = cfg->alert_mod;
		*dev = cfg->alert_dev;
		return 0;

	default:
		return EINVAL;
	}
}

int hail_sip_audio_config_set(int role, const char *mod, const char *dev)
{
	char *mod_field;
	char *dev_field;
	int err;

	if (!mod || !dev)
		return EINVAL;

	err = hail_sip_audio_fields(role, &mod_field, &dev_field);
	if (err)
		return err;

	if (strlen(mod) >= HAIL_AUDIO_MODULE_SIZE ||
	    strlen(dev) >= HAIL_AUDIO_DEVICE_SIZE)
		return ENAMETOOLONG;

	str_ncpy(mod_field, mod, HAIL_AUDIO_MODULE_SIZE);
	str_ncpy(dev_field, dev, HAIL_AUDIO_DEVICE_SIZE);

	return 0;
}

const char *hail_sip_audio_config_get(int role, bool device)
{
	char *mod_field;
	char *dev_field;

	if (hail_sip_audio_fields(role, &mod_field, &dev_field))
		return NULL;

	return device ? dev_field : mod_field;
}

enum {
	HAIL_AUDIO_PROBE_SRATE = 8000,
	HAIL_AUDIO_PROBE_PTIME = 20,
};

static void hail_sip_probe_read(struct auframe *af, void *arg)
{
	(void)af;
	(void)arg;
}

static void hail_sip_probe_error(int err, const char *str, void *arg)
{
	(void)err;
	(void)str;
	(void)arg;
}

static void hail_sip_probe_write(struct auframe *af, void *arg)
{
	(void)arg;
	auframe_mute(af);
}

int hail_sip_audio_probe(int role, const char *mod, const char *dev)
{
	struct ausrc_st *src = NULL;
	struct auplay_st *play = NULL;
	int err;

	if (!mod || !dev)
		return EINVAL;

	switch (role) {

	case 0: {
		struct ausrc_prm prm = {
			.srate = HAIL_AUDIO_PROBE_SRATE,
			.ch    = 1,
			.ptime = HAIL_AUDIO_PROBE_PTIME,
			.fmt   = AUFMT_S16LE,
		};

		err = ausrc_alloc(&src, baresip_ausrcl(), mod, &prm, dev,
				  hail_sip_probe_read, hail_sip_probe_error,
				  NULL);
		mem_deref(src);
		return err;
	}

	case 1: {
		struct auplay_prm prm = {
			.srate = HAIL_AUDIO_PROBE_SRATE,
			.ch    = 1,
			.ptime = HAIL_AUDIO_PROBE_PTIME,
			.fmt   = AUFMT_S16LE,
		};

		err = auplay_alloc(&play, baresip_auplayl(), mod, &prm, dev,
				   hail_sip_probe_write, NULL);
		mem_deref(play);
		return err;
	}

	default:
		return EINVAL;
	}
}
