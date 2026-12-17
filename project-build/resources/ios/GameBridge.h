#ifndef WHATEVER_GAME_BRIDGE_H
#define WHATEVER_GAME_BRIDGE_H

#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>

// Main-thread calls only. Swift owns the view, Rust retains its Metal layer.
bool whatever_ios_attach(const char *game, const char *data, void *layer, uint32_t width, uint32_t height);
void whatever_ios_viewport(uint32_t width, uint32_t height, float scale, float refresh,
                           float top, float right, float bottom, float left);
void whatever_ios_active(bool active);
void whatever_ios_detach(void);
bool whatever_ios_frame(void);
void whatever_ios_touch(uint32_t id, uint8_t phase, float x, float y, float pressure);

// GameKit calls stay on the main thread. The Rust bridge owns the queue.
void whatever_gc_auth(bool signed_in);
void whatever_gc_loaded(bool success);
void whatever_gc_result(const char *identifier, bool leaderboard, bool success);
// 0 empty, 1 unlock, 2 score, 3 achievements, 4 dashboard, 5 access point.
uint8_t whatever_gc_next(uint8_t *identifier, size_t capacity, int32_t *value);

// Real-time audio callback. Both planes have room for count float samples.
void whatever_ios_mix(float *left, float *right, size_t count);

// Network.framework uses opaque numeric handles, never player pointers.
bool whatever_quic_verify(uint64_t id, bool trusted, const uint8_t *der, size_t size);
void whatever_quic_ready(uint64_t id, size_t max_datagram);
void whatever_quic_data(uint64_t id, const uint8_t *data, size_t size, bool datagram);
void whatever_quic_sent(uint64_t id);
void whatever_quic_closed(uint64_t id, const char *reason);

#endif
