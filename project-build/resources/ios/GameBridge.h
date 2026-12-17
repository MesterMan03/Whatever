#ifndef WHATEVER_GAME_BRIDGE_H
#define WHATEVER_GAME_BRIDGE_H

#include <stdbool.h>
#include <stdint.h>

// Main-thread calls only. Swift owns the view, Rust retains its Metal layer.
bool whatever_ios_attach(const char *game, const char *data, void *layer, uint32_t width, uint32_t height);
void whatever_ios_viewport(uint32_t width, uint32_t height, float scale, float refresh,
                           float top, float right, float bottom, float left);
void whatever_ios_active(bool active);
void whatever_ios_detach(void);
bool whatever_ios_frame(void);
void whatever_ios_touch(uint32_t id, uint8_t phase, float x, float y, float pressure);

#endif
