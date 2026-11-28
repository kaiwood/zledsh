#include <signal.h>

static int pipe_ignored;

/* Rust sets SIGPIPE to SIG_IGN before calling Rust main. Save what exec
 * actually inherited so the shell can restore it at launch. */
__attribute__((constructor)) static void save_pipe_disposition(void) {
    struct sigaction entry;
    if (sigaction(SIGPIPE, 0, &entry) == 0)
        pipe_ignored = entry.sa_handler == SIG_IGN;
}

int zledsh_pipe_ignored_on_entry(void) { return pipe_ignored; }
