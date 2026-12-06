#ifndef HAIL_SPIKE_ENGINE_H
#define HAIL_SPIKE_ENGINE_H

#include <stdbool.h>

enum hail_spike_event {
	HAIL_SPIKE_REGISTERED = 1,
	HAIL_SPIKE_REGISTER_FAILED = 2,
	HAIL_SPIKE_INCOMING = 3,
	HAIL_SPIKE_RINGING = 4,
	HAIL_SPIKE_ESTABLISHED = 5,
	HAIL_SPIKE_CLOSED = 6,
	HAIL_SPIKE_COMMAND_FAILED = 7,
};

struct hail_spike_config {
	const char *aor;
	const char *auth_pass;
	const char *ca_pem;
};

typedef void (hail_spike_event_h)(int event, int code, const char *text,
				  void *arg);

int  hail_spike_start(const struct hail_spike_config *config,
		      hail_spike_event_h *eh, void *arg);
int  hail_spike_dial(const char *uri);
int  hail_spike_answer(void);
int  hail_spike_hangup(void);
int  hail_spike_hold(bool hold);
int  hail_spike_stop(void);

#endif
