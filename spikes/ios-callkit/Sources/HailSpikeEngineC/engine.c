#include <errno.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#include <re.h>
#include <baresip.h>
#include "hail_spike_engine.h"

extern const struct mod_export *mod_table[];

enum command {
	CMD_DIAL = 1,
	CMD_ANSWER,
	CMD_HANGUP,
	CMD_HOLD,
	CMD_RESUME,
	CMD_QUIT,
};

enum state {
	STATE_IDLE = 0,
	STATE_STARTING,
	STATE_RUNNING,
	STATE_STOPPING,
};

struct stages {
	bool libre;
	bool conf;
	bool baresip;
	bool modules;
	bool user_agents;
	bool events;
};

struct engine {
	pthread_mutex_t lock;
	pthread_cond_t cond;
	pthread_t thread;
	enum state state;
	bool start_done;
	int start_err;
	struct mqueue *mq;
	struct ua *ua;
	struct call *call;
	hail_spike_event_h *eh;
	void *arg;
	char *aor;
	char *auth_pass;
	char *ca_pem;
};

static struct engine eng = {
	.lock = PTHREAD_MUTEX_INITIALIZER,
	.cond = PTHREAD_COND_INITIALIZER,
};

static const char config_text[] =
	"sip_listen\t0.0.0.0:0\n"
	"sip_transports\tudp,tcp,tls\n"
	"sip_verify_server\tyes\n"
	"call_max_calls\t1\n"
	"audio_player\taudiounit,default\n"
	"audio_alert\taudiounit,default\n"
	"audio_source\taudiounit,default\n";

static void emit(int event, int code, const char *text)
{
	if (eng.eh)
		eng.eh(event, code, text, eng.arg);
}

static const char *command_name(int id)
{
	switch (id) {

	case CMD_DIAL:   return "dial";
	case CMD_ANSWER: return "answer";
	case CMD_HANGUP: return "hangup";
	case CMD_HOLD:   return "hold";
	case CMD_RESUME: return "resume";
	case CMD_QUIT:   return "quit";
	default:         return "unknown";
	}
}

static void wipe_free(char **sp)
{
	volatile char *p = *sp;

	while (p && *p)
		*p++ = '\0';

	free(*sp);
	*sp = NULL;
}

static void release_config(void)
{
	wipe_free(&eng.auth_pass);
	free(eng.aor);
	eng.aor = NULL;
	free(eng.ca_pem);
	eng.ca_pem = NULL;
}

static int copy_string(char **dst, const char *src)
{
	if (!src) {
		*dst = NULL;
		return 0;
	}

	*dst = strdup(src);

	return *dst ? 0 : ENOMEM;
}

static int copy_config(const struct hail_spike_config *config)
{
	int err;

	err  = copy_string(&eng.aor, config->aor);
	err |= copy_string(&eng.auth_pass, config->auth_pass);
	err |= copy_string(&eng.ca_pem, config->ca_pem);
	if (err) {
		release_config();
		return ENOMEM;
	}

	return 0;
}

static void event_handler(enum bevent_ev ev, struct bevent *event, void *arg)
{
	struct call *call = bevent_get_call(event);
	const char *text = bevent_get_text(event);
	(void)arg;

	switch (ev) {

	case BEVENT_REGISTER_OK:
		emit(HAIL_SPIKE_REGISTERED, 0, NULL);
		break;

	case BEVENT_REGISTER_FAIL:
		emit(HAIL_SPIKE_REGISTER_FAILED, 0, text);
		break;

	case BEVENT_CALL_INCOMING:
		if (!call || eng.call) {
			warning("hail-spike: ignoring a second incoming call\n");
			break;
		}
		eng.call = call;
		emit(HAIL_SPIKE_INCOMING, 0, call_peeruri(call));
		break;

	case BEVENT_CALL_RINGING:
	case BEVENT_CALL_PROGRESS:
		if (call && call == eng.call)
			emit(HAIL_SPIKE_RINGING, 0, NULL);
		break;

	case BEVENT_CALL_ESTABLISHED:
		if (call && call == eng.call)
			emit(HAIL_SPIKE_ESTABLISHED, 0, NULL);
		break;

	case BEVENT_CALL_CLOSED:
		if (call && call == eng.call) {
			eng.call = NULL;
			emit(HAIL_SPIKE_CLOSED, call_scode(call), text);
		}
		break;

	default:
		break;
	}
}

static void command_handler(int id, void *data, void *arg)
{
	struct call *call = NULL;
	int err = 0;
	(void)arg;

	switch (id) {

	case CMD_DIAL:
		if (eng.call) {
			err = EBUSY;
		}
		else {
			err = ua_connect(eng.ua, &call, NULL, data,
					 VIDMODE_OFF);
			if (!err)
				eng.call = call;
		}
		free(data);
		break;

	case CMD_ANSWER:
		err = eng.call ? ua_answer(eng.ua, eng.call, VIDMODE_OFF)
			       : ENOENT;
		break;

	case CMD_HANGUP:
		if (!eng.call) {
			err = ENOENT;
			break;
		}
		ua_hangup(eng.ua, eng.call, 0, NULL);
		eng.call = NULL;
		break;

	case CMD_HOLD:
	case CMD_RESUME:
		err = eng.call ? call_hold(eng.call, id == CMD_HOLD) : ENOENT;
		break;

	case CMD_QUIT:
		re_cancel();
		break;

	default:
		err = EINVAL;
		break;
	}

	if (err)
		emit(HAIL_SPIKE_COMMAND_FAILED, err, command_name(id));
}

static int load_modules(void)
{
	size_t i;
	int err;

	for (i = 0; mod_table[i]; i++) {
		struct mod *m = NULL;

		if (!strcmp(mod_table[i]->name, "uuid"))
			continue;

		err = mod_add(&m, mod_table[i]);
		if (err)
			return err;
	}

	return 0;
}

static int engine_init(struct stages *st)
{
	struct mqueue *mq = NULL;
	int err;

	st->libre = true;
	err = libre_init();
	if (err)
		goto out;

	st->conf = true;
	err = conf_configure_buf((const uint8_t *)config_text,
				 sizeof(config_text) - 1);
	if (err)
		goto out;

	st->baresip = true;
	err = baresip_init(conf_config());
	if (err)
		goto out;

	st->user_agents = true;
	err = ua_init("hail-x1-spike", true, true, true);
	if (err)
		goto out;

	if (eng.ca_pem) {
		err = uag_tls() ? tls_add_capem(uag_tls(), eng.ca_pem)
				: EINVAL;
		if (err)
			goto out;
	}

	st->modules = true;
	err = load_modules();
	if (err)
		goto out;

	st->events = true;
	err = bevent_register(event_handler, NULL);
	if (err)
		goto out;

	err = mqueue_alloc(&mq, command_handler, NULL);
	if (err)
		goto out;

	pthread_mutex_lock(&eng.lock);
	eng.mq = mq;
	pthread_mutex_unlock(&eng.lock);

	err = ua_alloc(&eng.ua, eng.aor);
	if (err)
		goto out;

	if (eng.auth_pass) {
		err = account_set_auth_pass(ua_account(eng.ua),
					    eng.auth_pass);
		if (err)
			goto out;
	}

	err = ua_register(eng.ua);

 out:
	release_config();

	return err;
}

static void engine_close(const struct stages *st)
{
	struct mqueue *mq;

	if (st->user_agents) {
		ua_stop_all(true);
		ua_close();
	}
	eng.ua = NULL;
	eng.call = NULL;

	if (st->events)
		bevent_unregister(event_handler);

	pthread_mutex_lock(&eng.lock);
	mq = eng.mq;
	eng.mq = NULL;
	pthread_mutex_unlock(&eng.lock);
	mem_deref(mq);

	if (st->conf)
		conf_close();
	if (st->baresip)
		baresip_close();
	if (st->modules)
		mod_close();
	if (st->libre) {
		re_thread_async_close();
		libre_close();
	}
}

static void *engine_main(void *unused)
{
	struct stages st;
	int err;
	(void)unused;

	memset(&st, 0, sizeof(st));

	err = engine_init(&st);

	pthread_mutex_lock(&eng.lock);
	eng.start_err = err;
	eng.start_done = true;
	pthread_cond_broadcast(&eng.cond);
	pthread_mutex_unlock(&eng.lock);

	if (!err) {
		err = re_main(NULL);
		if (err)
			emit(HAIL_SPIKE_COMMAND_FAILED, err, "re_main");
	}

	engine_close(&st);

	return NULL;
}

int hail_spike_start(const struct hail_spike_config *config,
		     hail_spike_event_h *eh, void *arg)
{
	int err;

	if (!config || !config->aor || !eh)
		return EINVAL;

	pthread_mutex_lock(&eng.lock);
	if (eng.state != STATE_IDLE) {
		pthread_mutex_unlock(&eng.lock);
		return EALREADY;
	}
	eng.state = STATE_STARTING;
	eng.start_done = false;
	eng.start_err = 0;
	pthread_mutex_unlock(&eng.lock);

	eng.eh = eh;
	eng.arg = arg;

	err = copy_config(config);
	if (!err) {
		err = pthread_create(&eng.thread, NULL, engine_main, NULL);
		if (err)
			release_config();
	}
	if (err) {
		pthread_mutex_lock(&eng.lock);
		eng.state = STATE_IDLE;
		pthread_mutex_unlock(&eng.lock);
		return err;
	}

	pthread_mutex_lock(&eng.lock);
	while (!eng.start_done)
		pthread_cond_wait(&eng.cond, &eng.lock);
	err = eng.start_err;
	if (!err)
		eng.state = STATE_RUNNING;
	pthread_mutex_unlock(&eng.lock);

	if (err) {
		pthread_join(eng.thread, NULL);
		pthread_mutex_lock(&eng.lock);
		eng.state = STATE_IDLE;
		pthread_mutex_unlock(&eng.lock);
	}

	return err;
}

static int push(int id, void *data)
{
	int err;

	pthread_mutex_lock(&eng.lock);
	if (eng.state != STATE_RUNNING || !eng.mq)
		err = ENOTCONN;
	else
		err = mqueue_push(eng.mq, id, data);
	pthread_mutex_unlock(&eng.lock);

	return err;
}

int hail_spike_dial(const char *uri)
{
	char *copy;
	int err;

	if (!uri)
		return EINVAL;

	copy = strdup(uri);
	if (!copy)
		return ENOMEM;

	err = push(CMD_DIAL, copy);
	if (err)
		free(copy);

	return err;
}

int hail_spike_answer(void)
{
	return push(CMD_ANSWER, NULL);
}

int hail_spike_hangup(void)
{
	return push(CMD_HANGUP, NULL);
}

int hail_spike_hold(bool hold)
{
	return push(hold ? CMD_HOLD : CMD_RESUME, NULL);
}

int hail_spike_stop(void)
{
	bool thread_gone;
	int err;

	pthread_mutex_lock(&eng.lock);
	if (eng.state != STATE_RUNNING) {
		pthread_mutex_unlock(&eng.lock);
		return 0;
	}
	thread_gone = eng.mq == NULL;
	err = thread_gone ? 0 : mqueue_push(eng.mq, CMD_QUIT, NULL);
	if (!err)
		eng.state = STATE_STOPPING;
	pthread_mutex_unlock(&eng.lock);

	if (err)
		return err;

	pthread_join(eng.thread, NULL);

	pthread_mutex_lock(&eng.lock);
	eng.state = STATE_IDLE;
	pthread_mutex_unlock(&eng.lock);

	return 0;
}
