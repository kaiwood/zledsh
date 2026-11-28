#include <stddef.h>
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
