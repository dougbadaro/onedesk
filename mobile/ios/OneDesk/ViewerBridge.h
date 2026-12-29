#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct OneDeskViewer OneDeskViewer;
typedef void (*OneDeskDraw)(void *context, const uint32_t *pixels,
                            uint32_t width, uint32_t height, int32_t route);

OneDeskViewer *onedesk_viewer_open(const char *invite, bool saved, char *error, size_t capacity);
bool onedesk_viewer_receive(const OneDeskViewer *viewer, void *context, OneDeskDraw draw,
                           char *error, size_t capacity);
void onedesk_viewer_interrupt(const OneDeskViewer *viewer);
void onedesk_viewer_close(OneDeskViewer *viewer);
