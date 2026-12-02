#include <errno.h>
#include <stdlib.h>
#include <limits.h>
#include <stddef.h>
#include <string.h>
#include <langinfo.h>
#include <strings.h>
#include <wchar.h>
#include <wctype.h>

/* Keep the platform's opaque mbstate_t in C. Zero marks a malformed byte. */
size_t zledsh_character_lengths(const char *input, size_t len, size_t *lengths,
                                unsigned char *blanks) {
    mbstate_t state = {0};
    size_t count = 0;
    while (len != 0) {
        wchar_t ch;
        size_t width = mbrtowc(&ch, input, len, &state);
        if (blanks != NULL)
            blanks[count] = width > 0 && width <= len && iswblank(ch);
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

int zledsh_utf8_codeset(void) {
    const char *codeset = nl_langinfo(CODESET);
    return strcasecmp(codeset, "UTF-8") == 0 || strcasecmp(codeset, "UTF8") == 0;
}

size_t zledsh_control_bytes(unsigned int control, char *output, size_t capacity) {
    mbstate_t state = {0};
    char bytes[MB_LEN_MAX];
    size_t count = wcrtomb(bytes, (wchar_t)control, &state);
    if (count > capacity)
        return 0;
    memcpy(output, bytes, count);
    return count;
}

/* Decode one character using the caller's active LC_CTYPE. */
size_t zledsh_character_number(const char *input, size_t len, unsigned int *number) {
    mbstate_t state = {0};
    wchar_t ch;
    size_t width = mbrtowc(&ch, input, len, &state);
    if (width > 0 && width <= len) {
        *number = (unsigned int)ch;
        return width;
    }
    return 0;
}

/* Report range errors without requiring platform-specific errno access in Rust. */
int zledsh_parse_double(const char *input, double *value) {
    char *end;
    errno = 0;
    *value = strtod(input, &end);
    return end != input && *end == '\0' && errno != ERANGE;
}
