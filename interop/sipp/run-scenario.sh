#!/bin/sh

sipp "$@" -trace_err -trace_msg >/dev/null 2>&1
rc=$?
if [ "$rc" -ne 0 ]; then
    echo "--- SIPp exit code $rc"
    cat /tmp/*_errors.log 2>/dev/null
    echo "--- SIP responses seen"
    grep -a "^SIP/2.0" /tmp/*_messages.log 2>/dev/null
fi
exit "$rc"
