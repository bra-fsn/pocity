#!/bin/sh
# Idempotent JetStream setup: streams TICK and EVENTS, durable pull consumer
# tick-workers, and KV buckets config, config_city, and locks.
set -eu

: "${NATS_URL:?}"

if nats --server "$NATS_URL" stream info TICK >/dev/null 2>&1; then
    echo "stream TICK exists"
else
    nats --server "$NATS_URL" stream add TICK \
        --subjects "tick.city.*" \
        --retention work \
        --storage file \
        --replicas 1 \
        --discard old \
        --max-age 6h \
        --defaults
    echo "created stream TICK"
fi

if nats --server "$NATS_URL" consumer info TICK tick-workers >/dev/null 2>&1; then
    echo "consumer tick-workers exists"
else
    nats --server "$NATS_URL" consumer add TICK tick-workers \
        --pull \
        --ack explicit \
        --wait 10m \
        --max-deliver 5 \
        --deliver all \
        --replay instant \
        --filter "tick.city.*" \
        --defaults
    echo "created consumer tick-workers"
fi

if nats --server "$NATS_URL" stream info EVENTS >/dev/null 2>&1; then
    echo "stream EVENTS exists"
else
    nats --server "$NATS_URL" stream add EVENTS \
        --subjects "city.>" \
        --subjects "player.>" \
        --subjects "world.>" \
        --retention limits \
        --storage file \
        --replicas 1 \
        --discard old \
        --max-age 7d \
        --max-bytes 1GB \
        --defaults
    echo "created stream EVENTS"
fi

add_kv() {
    bucket="$1"
    shift
    if nats --server "$NATS_URL" kv info "$bucket" >/dev/null 2>&1; then
        echo "kv ${bucket} exists"
    else
        nats --server "$NATS_URL" kv add "$bucket" "$@"
        echo "created kv ${bucket}"
    fi
}

add_kv config --history 5 --storage file
add_kv config_city --history 3 --storage file
add_kv locks --ttl 60s --history 1 --storage file
