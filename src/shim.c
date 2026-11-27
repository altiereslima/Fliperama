/* Shim do callback de log da libretro (variádico, estilo printf).
 * O Rust estável não define funções variádicas, então formatamos aqui e
 * repassamos a string pronta para o Rust. */
#include <stdarg.h>
#include <stdio.h>

typedef void (*fliperama_log_sink)(int level, const char *msg);
static fliperama_log_sink g_sink = 0;

void fliperama_set_log_sink(fliperama_log_sink f) { g_sink = f; }

void fliperama_core_log(int level, const char *fmt, ...)
{
	char buf[4096];
	va_list ap;
	if (!fmt)
		return;
	va_start(ap, fmt);
	vsnprintf(buf, sizeof(buf), fmt, ap);
	va_end(ap);
	buf[sizeof(buf) - 1] = 0;
	if (g_sink)
		g_sink(level, buf);
}
