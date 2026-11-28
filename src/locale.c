#include <stddef.h>
#include <stdlib.h>
#include <wchar.h>

/* Keep the platform's opaque mbstate_t in C. Zero marks a malformed byte. */
size_t zledsh_character_lengths(const char *input, size_t len, size_t *lengths) {
    mbstate_t state = {0};
    size_t count = 0;
    while (len != 0) {
        size_t width = mbrlen(input, len, &state);
        if (width == 0 || width > len) {
            state = (mbstate_t){0};
            lengths[count++] = 0;
            width = 1;
        } else {
            lengths[count++] = width;
        }
        input += width;
        len -= width;
    }
    return count;
}

size_t zledsh_max_character_width(void) {
    return MB_CUR_MAX;
}
