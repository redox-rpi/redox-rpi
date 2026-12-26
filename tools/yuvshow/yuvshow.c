/* yuvshow (#1261): shows YUV 4:2:0 frames on an overlay plane of the
 * display driver. The display hardware converts them to RGB and scales
 * them; the CPU only puts the frame into display memory.
 *
 *   yuvshow --pattern [--seconds N] [--size WxH] [--window WxH+X+Y] [--nv12]
 *       A still test picture (default 1280x720, 20 s): eight colour bars,
 *       white, yellow, cyan, green, magenta, red, blue, black; a white
 *       border of 4 pixels; in the middle a checkerboard of 16 pixel
 *       squares, for the edges.
 *   yuvshow --size WxH [--fps N] [--window WxH+X+Y]
 *       Raw YUV420 frames from standard input, at N frames a second
 *       (default 30), for example from
 *       ffmpeg -i clip.mp4 -f rawvideo -pix_fmt yuv420p -
 *
 * Without --window the frame fills the screen and keeps its aspect ratio.
 * It opens a VT of its own through inputd, as Orbital does, and inputd
 * switches back when it ends. Prints "yuvshow: PASS: ..." or "yuvshow:
 * FAIL: ..." and exits 0 or 1.
 *
 * The frame is one dumb buffer: Y, then Cb and Cr (or the pairs of NV12)
 * directly behind it, because Redox's ADD_FB2 keeps only the first plane's
 * place (redox-rpi/vc4d, place_yuv()).
 */

#include <drm_fourcc.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

#define NBUF 3

extern ssize_t redox_fpath(int fd, void *buf, size_t count);

struct buf {
	uint32_t handle, fb;
	uint64_t size;
	uint8_t *cpu;
};

static int fail(const char *what)
{
	printf("yuvshow: FAIL: %s (errno %d, %s)\n", what, errno, strerror(errno));
	return 1;
}

static double now(void)
{
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return ts.tv_sec + ts.tv_nsec / 1e9;
}

static void sleep_until(double t)
{
	double d = t - now();
	if (d > 0) {
		struct timespec ts = { (time_t)d, (long)((d - (time_t)d) * 1e9) };
		nanosleep(&ts, NULL);
	}
}

/* The VT number is the last number in the consumer handle's path. */
static int path_number(int fd)
{
	char path[256];
	ssize_t n = redox_fpath(fd, path, sizeof(path) - 1);
	if (n <= 0)
		return -1;
	path[n] = 0;
	char *p = path + n;
	while (p > path && p[-1] >= '0' && p[-1] <= '9')
		p--;
	return *p ? atoi(p) : -1;
}

/* A dumb buffer of width x height bytes. The driver counts in 32-bit
 * pixels, so it is a quarter as wide. */
static int create(int fd, uint32_t width, uint32_t height, uint32_t bpp, struct drm_mode_create_dumb *cd, uint8_t **cpu)
{
	memset(cd, 0, sizeof(*cd));
	cd->width = bpp == 32 ? width : width / 4;
	cd->height = height;
	cd->bpp = 32;
	if (drmIoctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, cd))
		return fail("CREATE_DUMB");
	struct drm_mode_map_dumb md = { .handle = cd->handle };
	if (drmIoctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &md))
		return fail("MAP_DUMB");
	*cpu = mmap(NULL, cd->size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, md.offset);
	if (*cpu == MAP_FAILED)
		return fail("mmap of the dumb buffer");
	return 0;
}

static void pattern(uint8_t *f, int w, int h, int pitch, int nv12)
{
	/* White, yellow, cyan, green, magenta, red, blue, black at full level,
	 * as Y, Cb, Cr in limited range: BT.601 below 720 lines, else BT.709,
	 * the choice the driver makes. */
	static const uint8_t bt601[8][3] = {
		{ 235, 128, 128 }, { 210, 16, 146 }, { 170, 166, 16 }, { 145, 54, 34 },
		{ 106, 202, 222 }, { 81, 90, 240 }, { 41, 240, 110 }, { 16, 128, 128 },
	};
	static const uint8_t bt709[8][3] = {
		{ 235, 128, 128 }, { 219, 16, 138 }, { 188, 154, 16 }, { 173, 42, 26 },
		{ 78, 214, 230 }, { 63, 102, 240 }, { 32, 240, 118 }, { 16, 128, 128 },
	};
	const uint8_t(*bars)[3] = h >= 720 ? bt709 : bt601;
	uint8_t *cb = f + pitch * h, *cr = cb + pitch * h / 4;
	for (int y = 0; y < h; y++)
		for (int x = 0; x < w; x++) {
			const uint8_t *c = bars[x * 8 / w];
			if (x >= w * 3 / 8 && x < w * 5 / 8 && y >= h * 3 / 8 && y < h * 5 / 8)
				c = bars[(x / 16 + y / 16) % 2 ? 0 : 7];
			if (x < 4 || y < 4 || x >= w - 4 || y >= h - 4)
				c = bars[0];
			f[y * pitch + x] = c[0];
			if (x % 2 || y % 2)
				continue;
			if (nv12) {
				cb[y / 2 * pitch + x] = c[1];
				cb[y / 2 * pitch + x + 1] = c[2];
			} else {
				cb[y / 2 * (pitch / 2) + x / 2] = c[1];
				cr[y / 2 * (pitch / 2) + x / 2] = c[2];
			}
		}
}

/* "WxH+X+Y" with a minus sign allowed in X and Y, as in "+-100". */
static int parse_window(const char *s, int *v)
{
	for (int i = 0; i < 4; i++) {
		char *end;
		v[i] = (int)strtol(s, &end, 10);
		if (end == s || *end != (i == 0 ? 'x' : i < 3 ? '+' : 0))
			return 0;
		s = end + 1;
	}
	return 1;
}

/* Reads size bytes; 0 at the end of the input. */
static int read_all(uint8_t *to, size_t size)
{
	size_t got = 0;
	while (got < size) {
		ssize_t n = read(0, to + got, size - got);
		if (n < 0 && errno == EINTR)
			continue;
		if (n <= 0)
			return 0;
		got += n;
	}
	return 1;
}

/* Reads one YUV420 frame without gaps into a frame with this pitch. */
static int read_frame(uint8_t *f, int w, int h, int pitch)
{
	if (pitch == w)
		return read_all(f, (size_t)w * h * 3 / 2);
	for (int y = 0; y < h; y++)
		if (!read_all(f + (size_t)y * pitch, w))
			return 0;
	f += (size_t)pitch * h;
	for (int y = 0; y < h; y++) /* Cb, then Cr */
		if (!read_all(f + (size_t)y * (pitch / 2), w / 2))
			return 0;
	return 1;
}

int main(int argc, char **argv)
{
	int still = 0, nv12 = 0, seconds = 20, w = 1280, h = 720, fps = 30;
	int win[4] = { 0 };
	setvbuf(stdout, NULL, _IONBF, 0);
	for (int i = 1; i < argc; i++) {
		if (!strcmp(argv[i], "--pattern"))
			still = 1;
		else if (!strcmp(argv[i], "--nv12"))
			nv12 = 1;
		else if (!strcmp(argv[i], "--seconds") && i + 1 < argc)
			seconds = atoi(argv[++i]);
		else if (!strcmp(argv[i], "--fps") && i + 1 < argc)
			fps = atoi(argv[++i]);
		else if (!strcmp(argv[i], "--size") && i + 1 < argc && sscanf(argv[i + 1], "%dx%d", &w, &h) == 2)
			i++;
		else if (!strcmp(argv[i], "--window") && i + 1 < argc && parse_window(argv[i + 1], win))
			i++;
		else {
			printf("usage: yuvshow --pattern [--seconds N] [--nv12] | [--fps N]  [--size WxH] [--window WxH+X+Y]\n");
			return 2;
		}
	}
	if (w < 16 || h < 16 || w > 1920 || h > 1920 || w % 2 || h % 2 || fps < 1 || seconds < 1) {
		printf("yuvshow: FAIL: frame size must be even, 16 to 1920; --fps and --seconds at least 1\n");
		return 2;
	}

	int consumer = open("/scheme/input/consumer", O_RDWR | O_CLOEXEC);
	if (consumer < 0)
		return fail("open /scheme/input/consumer");
	int vt = path_number(consumer);
	int fd = openat(consumer, "display", O_RDWR | O_CLOEXEC);
	if (fd < 0)
		return fail("open the display through the consumer handle");
	/* Overlay planes are only listed for clients that know them. */
	if (drmSetClientCap(fd, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1))
		return fail("DRM_CLIENT_CAP_UNIVERSAL_PLANES");

	drmModeRes *res = drmModeGetResources(fd);
	if (!res || res->count_connectors < 1 || res->count_crtcs < 1)
		return fail("drmModeGetResources");
	drmModeConnector *conn = drmModeGetConnector(fd, res->connectors[0]);
	if (!conn || conn->count_modes < 1)
		return fail("no mode");
	drmModeModeInfo mode = conn->modes[0];
	uint32_t crtc = res->crtcs[0], overlay = 0;
	int sw = mode.hdisplay, sh = mode.vdisplay;

	drmModePlaneRes *planes = drmModeGetPlaneResources(fd);
	for (uint32_t i = 0; planes && i < planes->count_planes && !overlay; i++) {
		drmModeObjectProperties *props =
			drmModeObjectGetProperties(fd, planes->planes[i], DRM_MODE_OBJECT_PLANE);
		for (uint32_t k = 0; props && k < props->count_props; k++) {
			drmModePropertyRes *p = drmModeGetProperty(fd, props->props[k]);
			if (p && !strcmp(p->name, "type") && props->prop_values[k] == DRM_PLANE_TYPE_OVERLAY)
				overlay = planes->planes[i];
			drmModeFreeProperty(p);
		}
		drmModeFreeObjectProperties(props);
	}
	if (!overlay)
		return fail("no overlay plane (is vc4d the display driver?)");

	int ww = win[0], wh = win[1], wx = win[2], wy = win[3];
	if (!ww) {
		/* Fill the screen, keep the aspect ratio. */
		ww = sw;
		wh = (int)((int64_t)sw * h / w);
		if (wh > sh) {
			wh = sh;
			ww = (int)((int64_t)sh * w / h);
		}
		wx = (sw - ww) / 2;
		wy = (sh - wh) / 2;
	}

	/* The screen behind it: black. */
	struct drm_mode_create_dumb cd;
	uint8_t *black;
	uint32_t black_fb;
	if (create(fd, sw, sh, 32, &cd, &black))
		return 1;
	memset(black, 0, cd.size);
	if (drmModeAddFB(fd, sw, sh, 24, 32, cd.pitch, cd.handle, &black_fb))
		return fail("ADD_FB");

	struct buf b[NBUF];
	int pitch = (w + 3) & ~3;
	size_t frame = (size_t)pitch * h * 3 / 2;
	for (int i = 0; i < (still ? 1 : NBUF); i++) {
		if (create(fd, pitch, h * 3 / 2, 8, &cd, &b[i].cpu))
			return 1;
		b[i].handle = cd.handle;
		b[i].size = cd.size;
		if (cd.pitch != (uint32_t)pitch || cd.size < frame) {
			printf("yuvshow: FAIL: the driver's pitch is %u, not %d\n", cd.pitch, pitch);
			return 1;
		}
		uint32_t handles[4] = { cd.handle, cd.handle, nv12 ? 0 : cd.handle };
		uint32_t pitches[4] = { pitch, nv12 ? pitch : pitch / 2, nv12 ? 0 : pitch / 2 };
		uint32_t offsets[4] = { 0, pitch * h, nv12 ? 0 : pitch * h * 5 / 4 };
		if (drmModeAddFB2(fd, w, h, nv12 ? DRM_FORMAT_NV12 : DRM_FORMAT_YUV420, handles, pitches, offsets,
				  &b[i].fb, 0))
			return fail("ADD_FB2 of a YUV frame");
	}
	printf("yuvshow: VT %d, screen %dx%d, plane %u, frames %dx%d %s shown at %dx%d+%d+%d\n", vt, sw, sh, overlay,
	       w, h, nv12 ? "NV12" : "YUV420", ww, wh, wx, wy);

	/* The first frame before the VT switches. */
	if (still)
		pattern(b[0].cpu, w, h, pitch, nv12);
	else if (!read_frame(b[0].cpu, w, h, pitch))
		return fail("no frame on standard input");

	int ctl = open("/scheme/input/control", O_WRONLY | O_CLOEXEC);
	size_t ev[2] = { 1 /* VT activate */, (size_t)vt };
	if (vt < 0 || ctl < 0 || write(ctl, ev, sizeof(ev)) != sizeof(ev))
		return fail("activate the VT through /scheme/input/control");
	close(ctl);
	if (drmModeSetCrtc(fd, crtc, black_fb, 0, 0, &conn->connector_id, 1, &mode))
		return fail("SET_CRTC");

	int n = 0, late = 0;
	double t_plane = 0, t_read = 0, start = now();
	for (;;) {
		double t = now();
		if (drmModeSetPlane(fd, overlay, crtc, b[n % NBUF].fb, 0, wx, wy, ww, wh, 0, 0, (uint32_t)w << 16,
				    (uint32_t)h << 16))
			return fail("SET_PLANE");
		t_plane += now() - t;
		n++;
		if (still) {
			printf("yuvshow: showing for %d s\n", seconds);
			sleep_until(start + seconds);
			break;
		}
		t = now();
		if (!read_frame(b[n % NBUF].cpu, w, h, pitch))
			break;
		t_read += now() - t;
		double due = start + (double)n / fps;
		if (now() > due + 1.0 / fps)
			late++;
		sleep_until(due);
	}
	double took = now() - start;

	if (drmModeSetPlane(fd, overlay, crtc, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))
		return fail("SET_PLANE off");
	printf("yuvshow: PASS: %d frames in %.2f s (%.1f fps), %d late, SET_PLANE %.3f ms, input and copy %.2f ms per frame\n",
	       n, took, n / took, late, t_plane * 1e3 / n, t_read * 1e3 / n);
	close(fd);
	close(consumer);
	return 0;
}
