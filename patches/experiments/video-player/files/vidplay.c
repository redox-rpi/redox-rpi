/* vidplay (#1261): a small video player, for the desktop and the console.
 *
 *   vidplay [--window | --console] [--fullscreen] [--seconds N] [--no-audio]
 *           [--threads N] [file]
 *
 * Keys: space pauses, left and right jump 10 s, up and down (or + and -)
 * change the volume by 10, f full screen, o open, q ends; Esc leaves full
 * screen, else ends.
 *
 * ffmpeg's libraries decode on the CPU. With the desktop running (or
 * --window) the player opens an Orbital window: swscale converts and scales
 * each frame into it, below it is a bar with play/pause, open, the time, a
 * seek bar and full screen; without a file it first shows a list of video
 * files. On the console (--console, or without the desktop) each frame goes
 * as YUV 4:2:0 to an overlay plane of vc4d; the display hardware converts and
 * scales it. Sound goes to /scheme/audio, and its clock sets the pace of the
 * pictures; without sound the system clock does.
 *
 * Threads: demux (file to packet queues), video (decode, copy into display
 * buffers), audio (decode, resample, write), and main (shows frames, keys).
 * Ends with a line "vidplay: PASS: ..." or "vidplay: FAIL: ...".
 */

#include <dirent.h>
#include <drm_fourcc.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

#include "libavcodec/avcodec.h"
#include "libavformat/avformat.h"
#include "libavutil/display.h"
#include "libavutil/pixdesc.h"
#include "libavutil/opt.h"
#include "libswresample/swresample.h"
#include "libswscale/swscale.h"

#include "font.h"

/* One on the screen, one the screen may still read, the rest ahead. */
#define NBUF 6
#define RATE 44100
#define CHUNK 1024 /* frames in one write */
/* Frames between a write and the loudspeaker: audiod takes a write while
 * it holds less than 2048, and the driver has four buffers of 512. */
#define AUDIO_DELAY ((2048 + CHUNK / 2 + 4 * 512) / (double)RATE)
#define QUEUE_SECONDS 1.5
#define QUEUE_BYTES (24 << 20)

extern ssize_t redox_fpath(int fd, void *buf, size_t count);
/* libredox in relibc: unlike mmap(), these do not round the length up to a
 * whole page, which Orbital refuses for a window that does not end on one. */
extern size_t redox_mmap_v1(void *addr, size_t unaligned_len, uint32_t prot, uint32_t flags, size_t fd,
			    uint64_t offset);
extern size_t redox_munmap_v1(void *addr, size_t unaligned_len);

/* inputd sends orbclient events. */
struct __attribute__((packed)) event {
	int64_t code, a, b;
};
#define EVENT_KEY 1
#define KEY_ESC 0x01
#define KEY_Q 0x10
#define KEY_SPACE 0x39
#define KEY_LEFT 0x4B
#define KEY_RIGHT 0x4D
#define KEY_F 0x21
#define KEY_O 0x18
#define KEY_UP 0x48
#define KEY_DOWN 0x50
#define KEY_PGUP 0x49
#define KEY_PGDN 0x51
#define KEY_ENTER 0x1C
#define KEY_BKSP 0x0E
/* Orbital's events (orbclient). */
#define EVENT_MOUSE 2
#define EVENT_BUTTON 3
#define EVENT_SCROLL 4
#define EVENT_QUIT 5
#define EVENT_RESIZE 8

struct node {
	AVPacket *pkt; /* NULL: end of the file */
	int serial;
	struct node *next;
};

struct queue {
	struct node *first, **last;
	int64_t bytes;
	double seconds;
	AVRational tb;
};

struct buf {
	uint32_t fb;
	uint8_t *cpu;
	enum { FREE, FILLING, READY, SHOWN, OLD } state;
	double pts;
	int serial;
	uint64_t order;
};

/* Everything below is shared under `lock`; `cond` says something changed. */
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cond = PTHREAD_COND_INITIALIZER;
static struct queue vq, aq;
static struct buf bufs[NBUF];
static int quit, paused, serial, video_done, audio_done;
static double seek_to = -1;
static double begin_at = -1; /* a jump goes to this time; what comes before is not shown */
static int video_serial = -1; /* the part of the film with a picture ready */
static double paused_at, paused_for; /* how long the player stood still */
static double clock_pts, clock_at; /* clock_pts was right at clock_at */
static int clock_serial = -1, clock_runs;
static double clock_max; /* the end of the sound written so far */
static int underruns, late_drops;
static int64_t decoded;

static AVFormatContext *fmt;
static int vs = -1, as = -1, audio_fd = -1;
static int width, height, pitch;

/* The last failure, for the window: says why a file cannot be played. */
static char why[256];
#define SAY(...)                                         \
	do {                                             \
		printf(__VA_ARGS__);                     \
		snprintf(why, sizeof(why), __VA_ARGS__); \
	} while (0)

static int fail(const char *what)
{
	int e = errno;
	SAY("vidplay: FAIL: %s (errno %d, %s)\n", what, e, strerror(e));
	return 1;
}

static int fail_av(const char *what, int err)
{
	SAY("vidplay: FAIL: %s: %s\n", what, av_err2str(err));
	return 1;
}

static double now(void)
{
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return ts.tv_sec + ts.tv_nsec / 1e9;
}

static void nap(double seconds)
{
	struct timespec ts = { (time_t)seconds, (long)((seconds - (time_t)seconds) * 1e9) };
	if (seconds > 0)
		nanosleep(&ts, NULL);
}

/* The time in the film; with the lock held. */
static double film_time(void)
{
	double t = clock_pts;
	if (clock_runs && !paused)
		t += now() - clock_at;
	return audio_fd >= 0 && !audio_done && t > clock_max ? clock_max : t;
}

/* Freezes or restarts the clock at its current time; with the lock held. */
static void set_paused(int on)
{
	double t = film_time();
	clock_pts = t;
	clock_at = now();
	if (on)
		paused_at = clock_at;
	else if (paused)
		paused_for += clock_at - paused_at;
	paused = on;
}

/* Packet queues ------------------------------------------------------- */

static void put(struct queue *q, AVPacket *pkt)
{
	struct node *n = calloc(1, sizeof(*n));
	n->pkt = pkt;
	n->serial = serial;
	*q->last = n;
	q->last = &n->next;
	if (pkt) {
		q->bytes += pkt->size;
		q->seconds += pkt->duration * av_q2d(q->tb);
	}
	pthread_cond_broadcast(&cond);
}

/* The next packet, or NULL when the player ends. */
static struct node *get(struct queue *q)
{
	while (!q->first && !quit)
		pthread_cond_wait(&cond, &lock);
	if (quit)
		return NULL;
	struct node *n = q->first;
	q->first = n->next;
	if (!q->first)
		q->last = &q->first;
	if (n->pkt) {
		q->bytes -= n->pkt->size;
		q->seconds -= n->pkt->duration * av_q2d(q->tb);
	}
	pthread_cond_broadcast(&cond);
	return n;
}

static void drop_node(struct node *n)
{
	av_packet_free(&n->pkt);
	free(n);
}

static void empty(struct queue *q)
{
	while (q->first) {
		struct node *n = q->first;
		q->first = n->next;
		drop_node(n);
	}
	q->last = &q->first;
	q->bytes = 0;
	q->seconds = 0;
}

static int enough(void)
{
	return vq.bytes + aq.bytes > QUEUE_BYTES ||
	       (vq.seconds > QUEUE_SECONDS && (as < 0 || aq.seconds > QUEUE_SECONDS));
}

static void *demux(void *arg)
{
	(void)arg;
	int ended = 0;
	for (;;) {
		pthread_mutex_lock(&lock);
		while (!quit && seek_to < 0 && (ended || enough()))
			pthread_cond_wait(&cond, &lock);
		if (quit) {
			pthread_mutex_unlock(&lock);
			return NULL;
		}
		double to = seek_to;
		pthread_mutex_unlock(&lock);

		if (to >= 0) {
			int err = av_seek_frame(fmt, -1, (int64_t)(to * AV_TIME_BASE), AVSEEK_FLAG_BACKWARD);
			if (err < 0)
				printf("vidplay: cannot jump to %.1f s: %s\n", to, av_err2str(err));
			pthread_mutex_lock(&lock);
			empty(&vq);
			empty(&aq);
			serial++;
			begin_at = to > 0 ? to : -1;
			if (seek_to == to) /* else another key came in */
				seek_to = -1;
			video_done = 0;
			audio_done = as < 0;
			pthread_cond_broadcast(&cond);
			pthread_mutex_unlock(&lock);
			ended = 0;
			continue;
		}

		AVPacket *pkt = av_packet_alloc();
		int err = av_read_frame(fmt, pkt);
		pthread_mutex_lock(&lock);
		if (seek_to >= 0) {
			av_packet_free(&pkt);
		} else if (err < 0) {
			if (err != AVERROR_EOF)
				printf("vidplay: reading the file: %s\n", av_err2str(err));
			av_packet_free(&pkt);
			put(&vq, NULL);
			if (as >= 0)
				put(&aq, NULL);
			ended = 1;
		} else if (pkt->stream_index == vs) {
			put(&vq, pkt);
		} else if (pkt->stream_index == as) {
			put(&aq, pkt);
		} else {
			av_packet_free(&pkt);
		}
		pthread_mutex_unlock(&lock);
	}
}

/* Video --------------------------------------------------------------- */

static void copy_plane(uint8_t *to, int to_pitch, const uint8_t *from, int from_pitch, int w, int h)
{
	for (int y = 0; y < h; y++)
		memcpy(to + (size_t)y * to_pitch, from + (ptrdiff_t)y * from_pitch, w);
}

/* Puts a decoded frame into a display buffer; 0 when the player ends. */
static int show_later(const AVFrame *f, int frame_serial)
{
	static uint64_t order;
	static double last_kept;
	double pts = f->best_effort_timestamp == AV_NOPTS_VALUE ? 0 : f->best_effort_timestamp * av_q2d(vq.tb);
	struct buf *b = NULL;

	pthread_mutex_lock(&lock);
	/* A file can only be entered at a key frame: after a jump the frames
	 * between that and the target are decoded, but not shown. */
	if (frame_serial == serial && pts < begin_at - 0.001) {
		pthread_mutex_unlock(&lock);
		return 1;
	}
	decoded++;
	/* Too late to be seen: save the copy, but show two a second. */
	if (frame_serial == serial && clock_serial == serial && !paused && pts < film_time() - 0.1 &&
	    now() - last_kept < 0.5) {
		late_drops++;
		pthread_mutex_unlock(&lock);
		return 1;
	}
	while (!quit && frame_serial == serial) {
		for (int i = 0; i < NBUF && !b; i++)
			if (bufs[i].state == FREE)
				b = &bufs[i];
		if (b)
			break;
		pthread_cond_wait(&cond, &lock);
	}
	if (quit || !b) {
		int go_on = !quit;
		pthread_mutex_unlock(&lock);
		return go_on;
	}
	b->state = FILLING;
	pthread_mutex_unlock(&lock);

	copy_plane(b->cpu, pitch, f->data[0], f->linesize[0], width, height);
	uint8_t *cb = b->cpu + (size_t)pitch * height, *cr = cb + (size_t)pitch * height / 4;
	copy_plane(cb, pitch / 2, f->data[1], f->linesize[1], width / 2, height / 2);
	copy_plane(cr, pitch / 2, f->data[2], f->linesize[2], width / 2, height / 2);

	pthread_mutex_lock(&lock);
	last_kept = now();
	b->pts = pts;
	b->serial = frame_serial;
	b->order = ++order;
	b->state = READY;
	video_serial = frame_serial;
	pthread_cond_broadcast(&cond);
	pthread_mutex_unlock(&lock);
	return 1;
}

static void *video(void *arg)
{
	AVCodecContext *dec = arg;
	AVFrame *f = av_frame_alloc();
	int have = -1;
	for (;;) {
		pthread_mutex_lock(&lock);
		struct node *n = get(&vq);
		double begin = begin_at;
		pthread_mutex_unlock(&lock);
		if (!n)
			return NULL;
		if (n->serial != have && have >= 0)
			avcodec_flush_buffers(dec);
		have = n->serial;
		/* On the way to the target only what later frames need. */
		dec->skip_frame = n->pkt && n->pkt->pts != AV_NOPTS_VALUE && n->pkt->pts * av_q2d(vq.tb) < begin - 0.001 ?
					  AVDISCARD_NONREF :
					  AVDISCARD_DEFAULT;
		int err = avcodec_send_packet(dec, n->pkt);
		if (err < 0 && err != AVERROR_EOF)
			printf("vidplay: video packet: %s\n", av_err2str(err));
		while (avcodec_receive_frame(dec, f) >= 0) {
			int go_on = 1;
			if (f->width >= width && f->height >= height &&
			    (f->format == AV_PIX_FMT_YUV420P || f->format == AV_PIX_FMT_YUVJ420P))
				go_on = show_later(f, have);
			av_frame_unref(f);
			if (!go_on) {
				drop_node(n);
				return NULL;
			}
		}
		if (!n->pkt) {
			pthread_mutex_lock(&lock);
			if (have == serial)
				video_done = 1;
			pthread_cond_broadcast(&cond);
			pthread_mutex_unlock(&lock);
		}
		drop_node(n);
	}
}

/* Audio --------------------------------------------------------------- */

static int16_t pcm[CHUNK * 2];
static int pcm_frames;

/* Writes one chunk and sets the clock by it; 0 when the player ends. `end`
 * is the film time at the end of the chunk. */
static int write_chunk(double end, int chunk_serial)
{
	static int running;
	pthread_mutex_lock(&lock);
	/* The sound also waits for the first picture: after a jump the decoder
	 * may need a moment to reach it. */
	while ((paused || (video_serial != chunk_serial && !video_done)) && !quit && chunk_serial == serial) {
		running = 0;
		pthread_cond_wait(&cond, &lock);
	}
	if (quit || chunk_serial != serial) {
		int go_on = !quit;
		running = 0;
		pthread_mutex_unlock(&lock);
		return go_on;
	}
	pthread_mutex_unlock(&lock);

	const uint8_t *p = (const uint8_t *)pcm;
	size_t left = sizeof(pcm);
	double before = now();
	while (left) {
		ssize_t n = write(audio_fd, p, left);
		if (n < 0 && (errno == EINTR || errno == EAGAIN)) {
			nap(0.005);
			continue;
		}
		if (n <= 0) {
			fail("write to /scheme/audio; going on without sound");
			return 0;
		}
		p += n;
		left -= n;
	}
	double t = now();

	pthread_mutex_lock(&lock);
	/* The buffers run full at the start; only a write that had to wait
	 * tells where the loudspeaker is. Until then, and after a gap, the
	 * first chunk starts the clock. */
	int waited = t - before > 0.002;
	if (clock_serial != chunk_serial || !running) {
		clock_pts = end - CHUNK / (double)RATE;
		clock_at = t;
		clock_serial = chunk_serial;
		clock_runs = 1;
		running = 1;
	} else if (waited) {
		/* Follow slowly, so that the pictures do not jump. */
		double measured = end - AUDIO_DELAY, guess = clock_pts + (t - clock_at);
		double off = measured - guess;
		if (off > 0.2 || off < -0.2) {
			underruns++;
			clock_pts = measured;
		} else {
			clock_pts = guess + off * 0.05;
		}
		clock_at = t;
	}
	clock_max = end;
	pthread_cond_broadcast(&cond);
	pthread_mutex_unlock(&lock);
	return 1;
}

static void *audio(void *arg)
{
	AVCodecContext *dec = arg;
	AVFrame *f = av_frame_alloc();
	AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
	SwrContext *swr = NULL;
	int16_t *out = NULL;
	int out_size = 0, have = -1, in_rate = 0, in_format = -1, in_channels = 0;
	for (;;) {
		pthread_mutex_lock(&lock);
		struct node *n = get(&aq);
		double begin = begin_at;
		pthread_mutex_unlock(&lock);
		if (!n)
			return NULL;
		if (n->serial != have && have >= 0) {
			avcodec_flush_buffers(dec);
			swr_free(&swr);
			in_rate = 0;
			pcm_frames = 0;
		}
		have = n->serial;
		int err = avcodec_send_packet(dec, n->pkt);
		if (err < 0 && err != AVERROR_EOF)
			printf("vidplay: audio packet: %s\n", av_err2str(err));
		while (avcodec_receive_frame(dec, f) >= 0) {
			if (f->best_effort_timestamp != AV_NOPTS_VALUE &&
			    f->best_effort_timestamp * av_q2d(aq.tb) + f->nb_samples / (double)f->sample_rate <= begin) {
				av_frame_unref(f);
				continue;
			}
			if (!swr || in_rate != f->sample_rate || in_format != f->format ||
			    in_channels != f->ch_layout.nb_channels) {
				swr_free(&swr);
				AVChannelLayout in = f->ch_layout;
				if (in.order == AV_CHANNEL_ORDER_UNSPEC)
					av_channel_layout_default(&in, f->ch_layout.nb_channels);
				err = swr_alloc_set_opts2(&swr, &stereo, AV_SAMPLE_FMT_S16, RATE, &in, f->format,
							  f->sample_rate, 0, NULL);
				if (err >= 0)
					err = swr_init(swr);
				if (err < 0) {
					fail_av("sound converter; going on without sound", err);
					goto off;
				}
				in_rate = f->sample_rate;
				in_format = f->format;
				in_channels = f->ch_layout.nb_channels;
			}
			int room = swr_get_out_samples(swr, f->nb_samples);
			if (room > out_size) {
				out = realloc(out, (size_t)room * 4);
				out_size = room;
			}
			uint8_t *to = (uint8_t *)out;
			int got = swr_convert(swr, &to, room, (const uint8_t **)f->extended_data, f->nb_samples);
			/* Film time at the end of what came out of the converter. */
			double end = f->best_effort_timestamp == AV_NOPTS_VALUE ?
					     0 :
					     f->best_effort_timestamp * av_q2d(aq.tb) + f->nb_samples / (double)in_rate;
			for (int i = 0; i < got;) {
				int part = CHUNK - pcm_frames < got - i ? CHUNK - pcm_frames : got - i;
				memcpy(pcm + pcm_frames * 2, out + i * 2, (size_t)part * 4);
				pcm_frames += part;
				i += part;
				if (pcm_frames == CHUNK) {
					pcm_frames = 0;
					if (!write_chunk(end - (got - i) / (double)RATE, have))
						goto off;
				}
			}
			av_frame_unref(f);
		}
		if (!n->pkt) {
			pthread_mutex_lock(&lock);
			if (have == serial) {
				clock_pts = film_time();
				clock_at = now();
				audio_done = 1;
			}
			pthread_cond_broadcast(&cond);
			pthread_mutex_unlock(&lock);
		}
		drop_node(n);
	}
off:
	/* The pictures go on with the system clock; keep the queue empty. */
	pthread_mutex_lock(&lock);
	clock_pts = film_time();
	clock_at = now();
	audio_done = 1;
	as = -1; /* also after a jump */
	while (!quit) {
		struct node *n = get(&aq);
		if (n)
			drop_node(n);
		audio_done = 1;
	}
	pthread_mutex_unlock(&lock);
	return NULL;
}

/* Setup helpers ------------------------------------------------------- */

static AVCodecContext *open_decoder(int stream, int threads)
{
	AVCodecParameters *par = fmt->streams[stream]->codecpar;
	const AVCodec *codec = avcodec_find_decoder(par->codec_id);
	if (!codec) {
		printf("vidplay: no decoder for %s\n", avcodec_get_name(par->codec_id));
		return NULL;
	}
	AVCodecContext *dec = avcodec_alloc_context3(codec);
	avcodec_parameters_to_context(dec, par);
	dec->pkt_timebase = fmt->streams[stream]->time_base;
	dec->thread_count = threads;
	int err = avcodec_open2(dec, codec, NULL);
	if (err < 0) {
		fail_av("open the decoder", err);
		return NULL;
	}
	return dec;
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

static int create(int fd, uint32_t w, uint32_t h, struct drm_mode_create_dumb *cd, uint8_t **cpu)
{
	memset(cd, 0, sizeof(*cd));
	cd->width = w;
	cd->height = h;
	cd->bpp = 32;
	if (drmIoctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, cd))
		return fail("CREATE_DUMB");
	struct drm_mode_map_dumb md = { .handle = cd->handle };
	if (drmIoctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &md))
		return fail("MAP_DUMB");
	*cpu = mmap(NULL, cd->size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, md.offset);
	return *cpu == MAP_FAILED ? fail("mmap of the dumb buffer") : 0;
}

static uint32_t find_overlay(int fd)
{
	uint32_t overlay = 0;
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
	return overlay;
}

/* Where the film is, also while a jump is under way; with the lock held. */
static double position(void)
{
	return seek_to >= 0 ? seek_to : clock_serial != serial ? (begin_at > 0 ? begin_at : 0) : film_time();
}

/* Jumps by `by` seconds; with the lock held. */
static void jump(double by, double length)
{
	double from = position();
	double to = (from > 0 ? from : 0) + by;
	if (length > 0 && to > length - 1)
		to = length - 1;
	if (by > 0 && to <= from)
		return;
	seek_to = to > 0 ? to : 0;
}

/* The volume of audiod, 0 to 100, as the tool `volume` sets it; -1 without. */
static int volume = -1;
static int want_redraw;

static int read_volume(void)
{
	char buf[16];
	int fd = open("/scheme/audio/volume", O_RDONLY | O_CLOEXEC);
	if (fd < 0)
		return -1;
	ssize_t n = read(fd, buf, sizeof(buf) - 1);
	close(fd);
	if (n <= 0)
		return -1;
	buf[n] = 0;
	return atoi(buf);
}

/* Up, Down, + and - change it by 10 (not saved: `volume` saves it). */
static void change_volume(int by)
{
	int v = read_volume();
	if (v < 0) {
		printf("vidplay: no volume control (/scheme/audio/volume)\n");
		return;
	}
	v += by;
	v = v < 0 ? 0 : v > 100 ? 100 : v;
	char buf[16];
	int fd = open("/scheme/audio/volume", O_WRONLY | O_CLOEXEC);
	int len = snprintf(buf, sizeof(buf), "%d", v);
	if (fd < 0 || write(fd, buf, len) != len)
		printf("vidplay: cannot set the volume: %s\n", strerror(errno));
	if (fd >= 0)
		close(fd);
	volume = read_volume();
	printf("vidplay: volume %d\n", volume);
	want_redraw = 1;
}

/* Whether a key event changes the volume, and by how much. */
static int volume_key(int key, int character)
{
	if (key == KEY_UP || character == '+')
		return 10;
	if (key == KEY_DOWN || character == '-')
		return -10;
	return 0;
}

/* Keys; with the lock held. */
static void keys(int consumer, double length)
{
	struct event ev[16];
	ssize_t n = read(consumer, ev, sizeof(ev));
	for (ssize_t i = 0; i < n / (ssize_t)sizeof(ev[0]); i++) {
		if (ev[i].code != EVENT_KEY || !(ev[i].b >> 8 & 1))
			continue;
		int key = ev[i].b & 0xff, by = volume_key(key, (int)ev[i].a);
		if (by) {
			change_volume(by);
		} else if (key == KEY_Q || key == KEY_ESC) {
			quit = 1;
		} else if (key == KEY_SPACE) {
			set_paused(!paused);
		} else if (key == KEY_LEFT || key == KEY_RIGHT) {
			jump(key == KEY_LEFT ? -10 : 10, length);
		}
	}
	pthread_cond_broadcast(&cond);
}

/* What is in the file: formats only, no names or titles. */
static void describe(void)
{
	AVStream *st = fmt->streams[vs];
	const char *pix = av_get_pix_fmt_name(st->codecpar->format);
	printf("vidplay: video %s %dx%d %s, %.2f fps, %.1f Mbit/s", avcodec_get_name(st->codecpar->codec_id),
	       st->codecpar->width, st->codecpar->height, pix ? pix : "unknown pixels", av_q2d(st->avg_frame_rate),
	       (st->codecpar->bit_rate ? st->codecpar->bit_rate : fmt->bit_rate) / 1e6);
	if (as >= 0) {
		AVCodecParameters *a = fmt->streams[as]->codecpar;
		printf("; sound %s %d Hz, %d channels", avcodec_get_name(a->codec_id), a->sample_rate,
		       a->ch_layout.nb_channels);
	}
	printf("\n");
	const uint8_t *matrix = av_stream_get_side_data(st, AV_PKT_DATA_DISPLAYMATRIX, NULL);
	double turn = matrix ? av_display_rotation_get((const int32_t *)matrix) : 0;
	if (turn > 1 || turn < -1)
		printf("vidplay: the picture is meant to be turned by %.0f degrees, this player shows it as stored\n", -turn);
}

/* Whether this player can show the video; if not, says why. */
static int playable(const AVCodecParameters *par)
{
	const char *codec = avcodec_get_name(par->codec_id);
	if (!avcodec_find_decoder(par->codec_id)) {
		SAY("vidplay: FAIL: no decoder for %s; H.264, HEVC, MPEG-1, 2 and 4, VP8 and VP9 work\n", codec);
		return 0;
	}
	if (par->format != AV_PIX_FMT_YUV420P && par->format != AV_PIX_FMT_YUVJ420P) {
		const AVPixFmtDescriptor *d = av_pix_fmt_desc_get(par->format);
		if (d && d->comp[0].depth > 8)
			SAY("vidplay: FAIL: %d-bit video (%s), only 8-bit video is possible\n", d->comp[0].depth, d->name);
		else
			SAY("vidplay: FAIL: colour format %s, only 4:2:0 is possible\n", d ? d->name : "unknown");
		return 0;
	}
	if (par->width > 1920 || par->height > 1920) {
		SAY("vidplay: FAIL: %dx%d is too large, at most 1920 pixels each way\n", par->width, par->height);
		return 0;
	}
	if (par->width < 16 || par->height < 16) {
		SAY("vidplay: FAIL: %dx%d is too small\n", par->width, par->height);
		return 0;
	}
	return 1;
}

/* The desktop window ---------------------------------------------------- */

#define BAR 40 /* height of the control bar */
#define BUTTON 40 /* width of a button in it */
#define ROW 28 /* a line of the file list */
#define LIST_Y 70 /* where the file list starts */
#define BLACK 0xFF000000u
#define BG 0xFF202020u
#define BAR_BG 0xFF303030u
#define FG 0xFFF0F0F0u
#define DIM 0xFF909090u
#define ACCENT 0xFF4A90D9u
#define SELECTED 0xFF3A4A60u

static int window_mode, fullscreen, at_end;
static int win_fd = -1, win_w, win_h;
static uint32_t *win_px;
static size_t win_size;
static const char *self_path = "vidplay";
static double shape = 16.0 / 9; /* width / height of the picture as shown */
static struct SwsContext *sws;
static int sws_w, sws_h;
static double convert_sum;
static int converts;

/* Mouse and bar; main thread only. */
static int mouse_x = -1, mouse_y = -1, mouse_left, dragging, want_open, bar_drawn, user_quit;
static double drag_to = -1, bar_until, last_click, last_present;

static void win_write(const char *msg)
{
	if (write(win_fd, msg, strlen(msg)) < 0)
		printf("vidplay: window: %s: %s\n", msg, strerror(errno));
}

static void win_title(const char *title)
{
	char t[300];
	snprintf(t, sizeof(t), "T,%s", title);
	win_write(t);
}

/* Maps the window's pixels after it got a new size. */
static int win_map(void)
{
	if (win_px)
		redox_munmap_v1(win_px, win_size);
	win_px = NULL;
	win_size = (size_t)win_w * win_h * 4;
	if (!win_size)
		return 0;
	size_t p = redox_mmap_v1(NULL, win_size, PROT_READ | PROT_WRITE, MAP_SHARED, (size_t)win_fd, 0);
	if (p > (size_t)-4096) {
		errno = (int)-(ssize_t)p;
		return fail("mmap of the window");
	}
	win_px = (uint32_t *)p;
	return 0;
}

static void win_resized(int w, int h)
{
	char msg[48];
	win_w = w;
	win_h = h;
	snprintf(msg, sizeof(msg), "S,%d,%d", w, h);
	win_write(msg);
	win_map();
	want_redraw = 1;
}

static int screen_w, screen_h;

/* Whether the desktop runs: Orbital answers for its screen's size. */
static int desktop_runs(void)
{
	int fd = open("/scheme/orbital/99.0", O_RDONLY | O_CLOEXEC);
	if (fd < 0)
		return 0;
	char path[256];
	ssize_t n = redox_fpath(fd, path, sizeof(path) - 1);
	if (n > 0) {
		/* [orbital:]99.0/width/height/scale */
		path[n] = 0;
		char *slash = strchr(path, '/');
		if (!slash || sscanf(slash, "/%d/%d", &screen_w, &screen_h) != 2)
			screen_w = screen_h = 0;
	}
	close(fd);
	return 1;
}

/* The window's size as Orbital made it, which may be smaller than asked
 * for (orbclient's sync_path). */
static int win_size_now(void)
{
	char path[512];
	ssize_t n = redox_fpath(win_fd, path, sizeof(path) - 1);
	if (n <= 0)
		return -1;
	path[n] = 0;
	/* [orbital:]flags/x/y/w/h/title */
	char *slash = strchr(path, '/');
	int x, y;
	return slash && sscanf(slash, "/%d/%d/%d/%d", &x, &y, &win_w, &win_h) == 4 ? 0 : -1;
}

/* Opens the window, or takes over the one the player had before it chose
 * another file (VIDPLAY_WINDOW_FD, see exec_picker). */
static int win_open(const char *title)
{
	const char *env = getenv("VIDPLAY_WINDOW_FD");
	if (env) {
		win_fd = atoi(env);
		unsetenv("VIDPLAY_WINDOW_FD");
		if (win_size_now() == 0) {
			win_title(title);
			want_redraw = 1;
			return win_map();
		}
		close(win_fd);
	}
	char path[512];
	/* 960x540 for the picture, or three quarters of a smaller screen. */
	win_w = 960;
	if (screen_w > 0 && win_w > screen_w * 3 / 4)
		win_w = screen_w * 3 / 4;
	win_h = win_w * 9 / 16 + BAR;
	if (screen_h > 0 && win_h > screen_h * 3 / 4)
		win_h = screen_h * 3 / 4;
	snprintf(path, sizeof(path), "/scheme/orbital/ar/-1/-1/%d/%d/%s", win_w, win_h, title);
	win_fd = open(path, O_RDWR);
	if (win_fd < 0)
		return fail("open a window on the desktop");
	win_size_now();
	want_redraw = 1;
	return win_map();
}

static void set_fullscreen(int on)
{
	fullscreen = on;
	win_write(on ? "F,M,1" : "F,M,0");
	bar_until = now() + 2.5;
	want_redraw = 1;
}

/* Drawing --------------------------------------------------------------- */

static void fill(int x, int y, int w, int h, uint32_t c)
{
	if (x < 0) {
		w += x;
		x = 0;
	}
	if (y < 0) {
		h += y;
		y = 0;
	}
	if (x + w > win_w)
		w = win_w - x;
	if (y + h > win_h)
		h = win_h - y;
	if (!win_px || w <= 0 || h <= 0)
		return;
	for (int j = y; j < y + h; j++) {
		uint32_t *row = win_px + (size_t)j * win_w + x;
		for (int i = 0; i < w; i++)
			row[i] = c;
	}
}

/* The next character of UTF-8 text as a glyph: ASCII and Latin-1, else '?'. */
static int next_glyph(const char **s)
{
	const unsigned char *p = (const unsigned char *)*s;
	int c = *p++;
	if (c >= 0x80) {
		int cp = -1;
		if ((c & 0xE0) == 0xC0 && (*p & 0xC0) == 0x80)
			cp = (c & 0x1F) << 6 | (*p++ & 0x3F);
		else
			while ((*p & 0xC0) == 0x80)
				p++;
		c = cp >= 0xA0 && cp <= 0xFF ? cp : '?';
	}
	*s = (const char *)p;
	if (c >= 0x20 && c <= 0x7E)
		return c - 0x20;
	if (c >= 0xA0 && c <= 0xFF)
		return c - 0xA0 + 95;
	return '?' - 0x20;
}

static int text_width(const char *s)
{
	int w = 0;
	while (*s)
		w += font_width[next_glyph(&s)];
	return w;
}

/* Text with its top at y, up to x_max; returns the x after it. */
static int text(int x, int y, const char *s, uint32_t color, int x_max)
{
	while (*s && win_px) {
		int g = next_glyph(&s), gw = font_width[g];
		if (x + gw > x_max)
			break;
		const unsigned char *a = font_alpha + font_offset[g];
		for (int j = 0; j < FONT_HEIGHT; j++) {
			int yy = y + j;
			if (yy < 0 || yy >= win_h)
				continue;
			for (int i = 0; i < gw; i++) {
				int xx = x + i, al = a[j * gw + i];
				if (!al || xx < 0 || xx >= win_w)
					continue;
				uint32_t *d = win_px + (size_t)yy * win_w + xx, o = *d, r = 0xFF000000u;
				for (int sh = 0; sh < 24; sh += 8) {
					int fc = color >> sh & 0xFF, bc = o >> sh & 0xFF;
					r |= (uint32_t)((fc * al + bc * (255 - al)) / 255) << sh;
				}
				*d = r;
			}
		}
		x += gw;
	}
	return x;
}

/* Text that ends in "..." where it does not fit. */
static void text_cut(int x, int y, const char *s, uint32_t color, int x_max)
{
	if (x + text_width(s) <= x_max) {
		text(x, y, s, color, x_max);
		return;
	}
	x = text(x, y, s, color, x_max - text_width("..."));
	text(x, y, "...", color, x_max);
}

static void icon_play(int cx, int cy, uint32_t c)
{
	for (int j = -8; j <= 8; j++)
		fill(cx - 6, cy + j, (8 - abs(j)) * 15 / 8 + 1, 1, c);
}

static void icon_pause(int cx, int cy, uint32_t c)
{
	fill(cx - 6, cy - 8, 4, 17, c);
	fill(cx + 2, cy - 8, 4, 17, c);
}

/* Open: a triangle over a bar. */
static void icon_open(int cx, int cy, uint32_t c)
{
	for (int j = 0; j < 8; j++)
		fill(cx - j, cy - 8 + j, 2 * j + 1, 1, c);
	fill(cx - 7, cy + 3, 15, 3, c);
}

/* Full screen: four corners. */
static void icon_full(int cx, int cy, uint32_t c)
{
	int r = 8, l = 6, t = 2;
	fill(cx - r, cy - r, l, t, c);
	fill(cx - r, cy - r, t, l, c);
	fill(cx + r - l + 1, cy - r, l, t, c);
	fill(cx + r - t + 1, cy - r, t, l, c);
	fill(cx - r, cy + r - t + 1, l, t, c);
	fill(cx - r, cy + r - l + 1, t, l, c);
	fill(cx + r - l + 1, cy + r - t + 1, l, t, c);
	fill(cx + r - t + 1, cy + r - l + 1, t, l, c);
}

static void clock_text(char *buf, size_t n, double t)
{
	int s = t > 0 ? (int)t : 0;
	if (s >= 3600)
		snprintf(buf, n, "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60);
	else
		snprintf(buf, n, "%d:%02d", s / 60, s % 60);
}

/* The bar: play/pause, open, the time, the seek bar, full screen. */
struct bar {
	int y, text_x, seek_x0, seek_x1;
};

static struct bar bar_layout(double length)
{
	struct bar b;
	char l[32], t[72];
	clock_text(l, sizeof(l), length);
	snprintf(t, sizeof(t), "%s / %s", l, l);
	b.y = win_h - BAR;
	b.text_x = 2 * BUTTON + 8;
	b.seek_x0 = b.text_x + text_width(t) + 20;
	b.seek_x1 = win_w - BUTTON - 16 - (volume >= 0 ? text_width("Vol 100") + 16 : 0);
	return b;
}

static int bar_shown(int stands)
{
	return !fullscreen || stands || dragging || now() < bar_until;
}

static double bar_position(struct bar b, double length)
{
	double f = (double)(mouse_x - b.seek_x0) / (b.seek_x1 - b.seek_x0);
	f = f < 0 ? 0 : f > 1 ? 1 : f;
	return f * length;
}

static void draw_bar(double t, double length, int stands)
{
	struct bar b = bar_layout(length);
	int cy = b.y + BAR / 2;
	fill(0, b.y, win_w, BAR, BAR_BG);
	if (stands)
		icon_play(BUTTON / 2, cy, FG);
	else
		icon_pause(BUTTON / 2, cy, FG);
	icon_open(BUTTON + BUTTON / 2, cy, FG);
	double pos = dragging && drag_to >= 0 ? drag_to : t;
	if (length > 0 && pos > length)
		pos = length;
	char tt[32], ll[32], s[72];
	clock_text(tt, sizeof(tt), pos);
	clock_text(ll, sizeof(ll), length);
	snprintf(s, sizeof(s), "%s / %s", tt, ll);
	text(b.text_x, cy - FONT_HEIGHT / 2, s, FG, b.seek_x0);
	if (b.seek_x1 > b.seek_x0 + 20) {
		int k = b.seek_x0 + (length > 0 ? (int)((b.seek_x1 - b.seek_x0) * (pos / length)) : 0);
		fill(b.seek_x0, cy - 2, b.seek_x1 - b.seek_x0, 4, DIM);
		fill(b.seek_x0, cy - 2, k - b.seek_x0, 4, ACCENT);
		fill(k - 5, cy - 7, 11, 14, FG);
	}
	if (volume >= 0) {
		char v[16];
		snprintf(v, sizeof(v), "Vol %d", volume);
		text(b.seek_x1 + 16, cy - FONT_HEIGHT / 2, v, FG, win_w - BUTTON);
	}
	icon_full(win_w - BUTTON / 2, cy, FG);
}

/* Shows frame b (black without one) and the bar; without the lock. */
static void present_window(struct buf *b, double t, double length, int stands)
{
	if (!win_px)
		return;
	int ah = fullscreen ? win_h : win_h - BAR;
	if (ah >= 2 && win_w >= 2) {
		int dw = win_w, dh = (int)(win_w / shape + 0.5);
		if (dh > ah) {
			dh = ah;
			dw = (int)(ah * shape + 0.5);
		}
		dw = dw < 2 ? 2 : dw & ~1;
		dh = dh < 2 ? 2 : dh & ~1;
		int dx = (win_w - dw) / 2, dy = (ah - dh) / 2;
		fill(0, 0, win_w, dy, BLACK);
		fill(0, dy + dh, win_w, ah - dy - dh, BLACK);
		fill(0, dy, dx, dh, BLACK);
		fill(dx + dw, dy, win_w - dx - dw, dh, BLACK);
		if (b) {
			double t0 = now();
			if (!sws || sws_w != dw || sws_h != dh) {
				sws_freeContext(sws);
				sws = sws_getContext(width, height, AV_PIX_FMT_YUV420P, dw, dh, AV_PIX_FMT_BGRA,
						     SWS_FAST_BILINEAR, NULL, NULL, NULL);
				sws_w = dw;
				sws_h = dh;
			}
			size_t luma = (size_t)pitch * height;
			const uint8_t *src[3] = { b->cpu, b->cpu + luma, b->cpu + luma / 4 * 5 };
			int src_pitch[3] = { pitch, pitch / 2, pitch / 2 };
			uint8_t *dst[1] = { (uint8_t *)(win_px + (size_t)dy * win_w + dx) };
			int dst_pitch[1] = { win_w * 4 };
			if (sws)
				sws_scale(sws, src, src_pitch, 0, height, dst, dst_pitch);
			convert_sum += now() - t0;
			converts++;
		} else {
			fill(dx, dy, dw, dh, BLACK);
		}
	}
	bar_drawn = bar_shown(stands);
	if (bar_drawn)
		draw_bar(t, length, stands);
	fsync(win_fd);
}

static void toggle_pause(void)
{
	if (at_end) {
		seek_to = 0;
		at_end = 0;
		if (paused)
			set_paused(0);
	} else {
		set_paused(!paused);
	}
	want_redraw = 1;
}

/* A click; with the lock held. */
static void click(double length)
{
	double t = now();
	int twice = t - last_click < 0.4;
	last_click = t;
	struct bar b = bar_layout(length);
	if (bar_drawn && mouse_y >= b.y) {
		if (mouse_x < BUTTON)
			toggle_pause();
		else if (mouse_x < 2 * BUTTON)
			want_open = 1;
		else if (mouse_x >= win_w - BUTTON)
			set_fullscreen(!fullscreen);
		else if (length > 0 && mouse_x >= b.seek_x0 - 8 && mouse_x <= b.seek_x1 + 8) {
			dragging = 1;
			drag_to = bar_position(b, length);
		}
	} else if (twice) {
		/* The first click paused it: undo that, then full screen. */
		toggle_pause();
		set_fullscreen(!fullscreen);
	} else {
		toggle_pause();
	}
	bar_until = t + 2.5;
	want_redraw = 1;
}

/* The window's events while a film plays; with the lock held. */
static void win_input(double length)
{
	struct event ev[16];
	ssize_t n;
	while ((n = read(win_fd, ev, sizeof(ev))) > 0) {
		for (ssize_t i = 0; i < n / (ssize_t)sizeof(ev[0]); i++) {
			struct event *e = &ev[i];
			if (e->code == EVENT_KEY && (e->b >> 8 & 1)) {
				int key = e->b & 0xff, by = volume_key(key, (int)e->a);
				if (by)
					change_volume(by);
				else if (key == KEY_Q)
					quit = user_quit = 1;
				else if (key == KEY_ESC && fullscreen)
					set_fullscreen(0);
				else if (key == KEY_ESC)
					quit = user_quit = 1;
				else if (key == KEY_SPACE)
					toggle_pause();
				else if (key == KEY_LEFT || key == KEY_RIGHT)
					jump(key == KEY_LEFT ? -10 : 10, length);
				else if (key == KEY_F)
					set_fullscreen(!fullscreen);
				else if (key == KEY_O)
					want_open = 1;
				want_redraw = 1;
			} else if (e->code == EVENT_QUIT) {
				quit = user_quit = 1;
			} else if (e->code == EVENT_RESIZE) {
				win_resized((int)e->a, (int)e->b);
			} else if (e->code == EVENT_MOUSE) {
				mouse_x = (int)e->a;
				mouse_y = (int)e->b;
				if (fullscreen) {
					if (!bar_drawn)
						want_redraw = 1;
					bar_until = now() + 2.5;
				}
				if (dragging) {
					drag_to = bar_position(bar_layout(length), length);
					want_redraw = 1;
				}
			} else if (e->code == EVENT_BUTTON) {
				int left = e->a & 1;
				if (left && !mouse_left) {
					click(length);
				} else if (!left && mouse_left && dragging) {
					dragging = 0;
					seek_to = drag_to;
					at_end = 0;
					drag_to = -1;
				}
				mouse_left = left;
			}
		}
	}
	pthread_cond_broadcast(&cond);
}

/* Shows the file list in the window again: runs the player anew in the same
 * window, which it takes over by VIDPLAY_WINDOW_FD. */
static void exec_picker(void)
{
	char fd_text[16];
	if (fullscreen)
		win_write("F,M,0");
	snprintf(fd_text, sizeof(fd_text), "%d", win_fd);
	setenv("VIDPLAY_WINDOW_FD", fd_text, 1);
	char *args[] = { (char *)self_path, "--window", NULL };
	execvp(self_path, args);
	fail("run the player again for the file list");
}

/* The file list ------------------------------------------------------------ */

static const char *video_ext[] = { ".mp4", ".m4v", ".mkv", ".webm", ".avi", ".ts", ".m2ts",
				   ".mts", ".mpg", ".mpeg", ".mov", NULL };

struct entry {
	char *name;
	int dir;
};

static int is_video(const char *name)
{
	const char *dot = strrchr(name, '.');
	for (int i = 0; dot && video_ext[i]; i++)
		if (!strcasecmp(dot, video_ext[i]))
			return 1;
	return 0;
}

static int entry_order(const void *a, const void *b)
{
	const struct entry *x = a, *y = b;
	if (x->dir != y->dir)
		return y->dir - x->dir;
	return strcasecmp(x->name, y->name);
}

static void join(char *to, size_t n, const char *dir, const char *name)
{
	snprintf(to, n, "%s%s%s", dir, dir[strlen(dir) - 1] == '/' ? "" : "/", name);
}

/* Folders and video files in dir, folders first. */
static struct entry *list_dir(const char *dir, int *count)
{
	struct entry *e = NULL;
	int n = 0, cap = 0;
	DIR *d = opendir(dir);
	struct dirent *de;
	while (d && (de = readdir(d))) {
		char path[1024];
		struct stat st;
		if (de->d_name[0] == '.')
			continue;
		join(path, sizeof(path), dir, de->d_name);
		int is_dir = stat(path, &st) == 0 && S_ISDIR(st.st_mode);
		if (!is_dir && !is_video(de->d_name))
			continue;
		if (n == cap) {
			cap = cap ? cap * 2 : 64;
			e = realloc(e, cap * sizeof(*e));
		}
		e[n].name = strdup(de->d_name);
		e[n].dir = is_dir;
		n++;
	}
	if (d)
		closedir(d);
	if (n)
		qsort(e, n, sizeof(*e), entry_order);
	*count = n;
	return e;
}

struct place {
	const char *name, *path;
	int x, w;
};

/* Lets the user choose a video file; NULL when the window was closed. */
static char *picker(void)
{
	struct place places[4];
	int n_places = 0;
	const char *home = getenv("HOME");
	struct stat st;
	if (home && stat(home, &st) == 0)
		places[n_places++] = (struct place){ "Home", home };
	if (stat("/scheme/boot", &st) == 0)
		places[n_places++] = (struct place){ "SD card", "/scheme/boot" };
	if (stat("/usr/share/vidplay", &st) == 0)
		places[n_places++] = (struct place){ "Samples", "/usr/share/vidplay" };
	places[n_places++] = (struct place){ "Computer", "/" };

	char dir[1024];
	snprintf(dir, sizeof(dir), "%s", places[0].path);
	win_title("Video player");
	struct entry *entries = NULL;
	int count = 0, sel = 0, top = 0, reload = 1, up = 0;
	for (;;) {
		if (reload) {
			for (int i = 0; i < count; i++)
				free(entries[i].name);
			free(entries);
			entries = list_dir(dir, &count);
			up = strcmp(dir, "/") != 0;
			sel = top = reload = 0;
			want_redraw = 1;
		}
		int rows = up + count, visible = (win_h - LIST_Y) / ROW, chosen = -1;
		if (visible < 1)
			visible = 1;
		struct event ev[16];
		ssize_t n;
		while ((n = read(win_fd, ev, sizeof(ev))) > 0) {
			for (ssize_t i = 0; i < n / (ssize_t)sizeof(ev[0]); i++) {
				struct event *e = &ev[i];
				if (e->code == EVENT_QUIT)
					return NULL;
				if (e->code == EVENT_RESIZE) {
					win_resized((int)e->a, (int)e->b);
				} else if (e->code == EVENT_KEY && (e->b >> 8 & 1)) {
					int key = e->b & 0xff;
					if (key == KEY_ESC || key == KEY_Q)
						return NULL;
					if (key == KEY_UP && sel > 0)
						sel--;
					if (key == KEY_DOWN && sel < rows - 1)
						sel++;
					if (key == KEY_PGUP)
						sel = sel > visible ? sel - visible : 0;
					if (key == KEY_PGDN)
						sel = sel + visible < rows ? sel + visible : rows - 1;
					if (key == KEY_ENTER && rows)
						chosen = sel;
					if (key == KEY_BKSP && up)
						chosen = 0;
					want_redraw = 1;
				} else if (e->code == EVENT_MOUSE) {
					mouse_x = (int)e->a;
					mouse_y = (int)e->b;
					int r = mouse_y >= LIST_Y ? top + (mouse_y - LIST_Y) / ROW : -1;
					if (r >= 0 && r < rows && r != sel) {
						sel = r;
						want_redraw = 1;
					}
				} else if (e->code == EVENT_SCROLL) {
					sel -= (int)e->b * 3;
					sel = sel < 0 ? 0 : sel >= rows ? rows - 1 : sel;
					want_redraw = 1;
				} else if (e->code == EVENT_BUTTON) {
					int left = e->a & 1;
					if (left && !mouse_left) {
						for (int p = 0; p < n_places; p++)
							if (mouse_y < LIST_Y - 30 && mouse_x >= places[p].x &&
							    mouse_x < places[p].x + places[p].w) {
								snprintf(dir, sizeof(dir), "%s", places[p].path);
								reload = 1;
							}
						int r = mouse_y >= LIST_Y ? top + (mouse_y - LIST_Y) / ROW : -1;
						if (r >= 0 && r < rows)
							chosen = r;
					}
					mouse_left = left;
				}
			}
		}
		if (chosen >= 0 && !reload) {
			if (up && chosen == 0) {
				char *slash = strrchr(dir, '/');
				if (slash == dir)
					dir[1] = 0;
				else if (slash)
					*slash = 0;
				reload = 1;
			} else {
				struct entry *e = &entries[chosen - up];
				char path[1024];
				join(path, sizeof(path), dir, e->name);
				if (!e->dir)
					return strdup(path);
				snprintf(dir, sizeof(dir), "%s", path);
				reload = 1;
			}
		}
		if (reload)
			continue;
		if (!want_redraw || !win_px) {
			nap(0.01);
			continue;
		}
		want_redraw = 0;
		if (sel < top)
			top = sel;
		if (sel >= top + visible)
			top = sel - visible + 1;
		fill(0, 0, win_w, win_h, BG);
		int x = 8;
		for (int p = 0; p < n_places; p++) {
			places[p].x = x;
			places[p].w = text_width(places[p].name) + 24;
			fill(x, 8, places[p].w, 28, strcmp(dir, places[p].path) ? BAR_BG : ACCENT);
			text(x + 12, 8 + (28 - FONT_HEIGHT) / 2, places[p].name, FG, x + places[p].w);
			x += places[p].w + 8;
		}
		text_cut(12, 44, dir, DIM, win_w - 12);
		for (int r = top; r < rows && r < top + visible; r++) {
			int y = LIST_Y + (r - top) * ROW;
			char label[300];
			if (r == sel)
				fill(0, y, win_w, ROW, SELECTED);
			if (up && r == 0)
				snprintf(label, sizeof(label), "..");
			else
				snprintf(label, sizeof(label), "%s%s", entries[r - up].name, entries[r - up].dir ? "/" : "");
			text_cut(16, y + (ROW - FONT_HEIGHT) / 2, label, up && r == 0 ? DIM : FG, win_w - 16);
		}
		if (!count)
			text(16, LIST_Y + up * ROW + (ROW - FONT_HEIGHT) / 2, "No video files here", DIM, win_w);
		fsync(win_fd);
	}
}

/* Says in the window why a file cannot be played; 1 when the user wants the
 * file list again. */
static int window_failed(const char *file)
{
	const char *w = strstr(why, "FAIL: ");
	char reason[256];
	snprintf(reason, sizeof(reason), "%s", w ? w + 6 : why[0] ? why : "it cannot be played");
	reason[strcspn(reason, "\n")] = 0;
	const char *name = strrchr(file, '/');
	name = name ? name + 1 : file;
	want_redraw = 1;
	for (;;) {
		struct event ev[16];
		ssize_t n;
		while ((n = read(win_fd, ev, sizeof(ev))) > 0) {
			for (ssize_t i = 0; i < n / (ssize_t)sizeof(ev[0]); i++) {
				struct event *e = &ev[i];
				if (e->code == EVENT_QUIT)
					return 0;
				if (e->code == EVENT_RESIZE)
					win_resized((int)e->a, (int)e->b);
				if (e->code == EVENT_KEY && (e->b >> 8 & 1))
					return (e->b & 0xff) != KEY_Q && (e->b & 0xff) != KEY_ESC;
				if (e->code == EVENT_BUTTON && (e->a & 1))
					return 1;
			}
		}
		if (want_redraw && win_px) {
			want_redraw = 0;
			fill(0, 0, win_w, win_h, BG);
			text(16, 16, "This file cannot be played:", FG, win_w - 16);
			text_cut(16, 44, name, DIM, win_w - 16);
			text_cut(16, 80, reason, FG, win_w - 16);
			text(16, 124, "Click or press a key for the file list; Esc ends.", DIM, win_w - 16);
			fsync(win_fd);
		}
		nap(0.02);
	}
}

/* Setup --------------------------------------------------------------- */

static int play(const char *file, int no_audio, int threads, double seconds, int start_full);

int main(int argc, char **argv)
{
	const char *file = NULL;
	int no_audio = 0, threads = 4, force = 0, start_full = 0, bad = 0;
	double seconds = 0;
	setvbuf(stdout, NULL, _IOLBF, 0);
	self_path = argv[0];
	for (int i = 1; i < argc; i++) {
		if (!strcmp(argv[i], "--no-audio"))
			no_audio = 1;
		else if (!strcmp(argv[i], "--seconds") && i + 1 < argc)
			seconds = atof(argv[++i]);
		else if (!strcmp(argv[i], "--threads") && i + 1 < argc)
			threads = atoi(argv[++i]);
		else if (!strcmp(argv[i], "--window"))
			force = 1;
		else if (!strcmp(argv[i], "--console"))
			force = 2;
		else if (!strcmp(argv[i], "--fullscreen"))
			start_full = 1;
		else if (argv[i][0] != '-' && !file)
			file = argv[i];
		else
			bad = 1;
	}
	window_mode = force == 1 || (force == 0 && desktop_runs());
	if (bad || (!file && !window_mode)) {
		printf("usage: vidplay [--window | --console] [--fullscreen] [--seconds N] [--no-audio] [--threads N] [file]\n"
		       "keys: space pause, left/right 10 s back/forward, up/down or +/- volume, f full screen, o open, q end\n");
		return 2;
	}
	if (window_mode) {
		if (win_open("Video player"))
			return 1;
		if (!file && !(file = picker()))
			return 0;
		const char *name = strrchr(file, '/');
		win_title(name ? name + 1 : file);
	}
	int result = play(file, no_audio, threads, seconds, start_full);
	if (window_mode && (want_open || (result && !user_quit && window_failed(file))))
		exec_picker();
	return result;
}

static int play(const char *file, int no_audio, int threads, double seconds, int start_full)
{
	int err = avformat_open_input(&fmt, file, NULL, NULL);
	if (err >= 0)
		err = avformat_find_stream_info(fmt, NULL);
	if (err == AVERROR_INVALIDDATA) {
		SAY("vidplay: FAIL: not a video file this player knows (MP4, MKV, WebM, AVI, MPEG-TS, MPEG-PS)\n");
		return 1;
	}
	if (err < 0)
		return fail_av(file, err);
	vs = av_find_best_stream(fmt, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
	as = no_audio ? -1 : av_find_best_stream(fmt, AVMEDIA_TYPE_AUDIO, -1, vs, NULL, 0);
	if (vs < 0)
		return fail_av("no video in this file", vs);
	AVCodecParameters *par = fmt->streams[vs]->codecpar;
	describe();
	if (!playable(par))
		return 1;
	width = par->width & ~1;
	height = par->height & ~1;
	pitch = (width + 31) & ~31;
	AVCodecContext *vdec = open_decoder(vs, threads), *adec = NULL;
	if (!vdec)
		return fail("no video decoder");
	if (as >= 0) {
		audio_fd = open("/scheme/audio", O_WRONLY | O_CLOEXEC);
		if (audio_fd < 0)
			printf("vidplay: no /scheme/audio, no sound\n");
		else if (!(adec = open_decoder(as, 1)))
			printf("vidplay: no decoder for this sound (%s), playing without sound\n",
			       avcodec_get_name(fmt->streams[as]->codecpar->codec_id));
		if (!adec)
			as = -1;
	}
	if (as < 0 && audio_fd >= 0) {
		close(audio_fd);
		audio_fd = -1;
	}
	audio_done = as < 0;
	if (as >= 0)
		volume = read_volume();
	vq.last = &vq.first;
	aq.last = &aq.first;
	vq.tb = fmt->streams[vs]->time_base;
	if (as >= 0)
		aq.tb = fmt->streams[as]->time_base;

	/* The picture's shape, with the pixels' shape. */
	shape = (double)width / height;
	AVRational sar = av_guess_sample_aspect_ratio(fmt, fmt->streams[vs], NULL);
	if (sar.num > 0 && sar.den > 0)
		shape *= av_q2d(sar);

	int consumer = -1, vt = -1, fd = -1, dw = 0, dh = 0, dx = 0, dy = 0;
	drmModeConnector *conn = NULL;
	drmModeModeInfo mode;
	uint32_t crtc = 0, overlay = 0, black_fb = 0;
	if (window_mode) {
		/* The same layout as on the plane; swscale reads it. */
		for (int i = 0; i < NBUF; i++)
			if (!(bufs[i].cpu = malloc((size_t)pitch * height * 3 / 2)))
				return fail("memory for the frames");
		if (start_full)
			set_fullscreen(1);
	} else {
		consumer = open("/scheme/input/consumer", O_RDWR | O_NONBLOCK | O_CLOEXEC);
		if (consumer < 0)
			return fail("open /scheme/input/consumer");
		vt = path_number(consumer);
		fd = openat(consumer, "display", O_RDWR | O_CLOEXEC);
		if (fd < 0)
			return fail("open the display");
		if (drmSetClientCap(fd, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1))
			return fail("DRM_CLIENT_CAP_UNIVERSAL_PLANES");
		drmModeRes *res = drmModeGetResources(fd);
		if (!res || res->count_connectors < 1 || res->count_crtcs < 1)
			return fail("drmModeGetResources");
		conn = drmModeGetConnector(fd, res->connectors[0]);
		if (!conn || conn->count_modes < 1)
			return fail("no mode");
		mode = conn->modes[0];
		crtc = res->crtcs[0];
		overlay = find_overlay(fd);
		if (!overlay)
			return fail("no overlay plane (is vc4d the display driver?)");

		/* Fill the screen, keep the picture's shape. */
		int sw = mode.hdisplay, sh = mode.vdisplay;
		dw = sw;
		dh = (int)(sw / shape + 0.5);
		if (dh > sh) {
			dh = sh;
			dw = (int)(sh * shape + 0.5);
		}
		/* No stripe of a few lines, as with 854x480 on a 16:9 screen. */
		if (sw - dw < sw / 100)
			dw = sw;
		if (sh - dh < sh / 100)
			dh = sh;
		dx = (sw - dw) / 2;
		dy = (sh - dh) / 2;

		struct drm_mode_create_dumb cd;
		uint8_t *black;
		if (create(fd, sw, sh, &cd, &black))
			return 1;
		memset(black, 0, cd.size);
		if (drmModeAddFB(fd, sw, sh, 24, 32, cd.pitch, cd.handle, &black_fb))
			return fail("ADD_FB");
		for (int i = 0; i < NBUF; i++) {
			/* Y, Cb and Cr in one buffer without gaps (vc4d's README). */
			if (create(fd, pitch / 4, height * 3 / 2, &cd, &bufs[i].cpu))
				return 1;
			if (cd.pitch != (uint32_t)pitch) {
				printf("vidplay: FAIL: the driver's pitch is %u, not %d\n", cd.pitch, pitch);
				return 1;
			}
			uint32_t luma = (uint32_t)pitch * height;
			uint32_t handles[4] = { cd.handle, cd.handle, cd.handle };
			uint32_t pitches[4] = { pitch, pitch / 2, pitch / 2 };
			uint32_t offsets[4] = { 0, luma, luma / 4 * 5 };
			if (drmModeAddFB2(fd, width, height, DRM_FORMAT_YUV420, handles, pitches, offsets, &bufs[i].fb, 0))
				return fail("ADD_FB2 of a YUV frame");
		}
	}

	double length = fmt->duration > 0 ? fmt->duration / (double)AV_TIME_BASE : 0;
	double fps = av_q2d(av_guess_frame_rate(fmt, fmt->streams[vs], NULL));
	if (!(fps > 1 && fps < 200))
		fps = 25;
	if (window_mode)
		printf("vidplay: %s %dx%d, %.2f fps, %.1f s, sound %s, in a window of %dx%d\n", vdec->codec->name,
		       width, height, fps, length, adec ? adec->codec->name : "none", win_w, win_h);
	else
		printf("vidplay: %s %dx%d, %.2f fps, %.1f s, sound %s, shown at %dx%d+%d+%d\n", vdec->codec->name,
		       width, height, fps, length, adec ? adec->codec->name : "none", dw, dh, dx, dy);

	pthread_t td, tv, ta;
	if (pthread_create(&td, NULL, demux, NULL) || pthread_create(&tv, NULL, video, vdec) ||
	    (adec && pthread_create(&ta, NULL, audio, adec)))
		return fail("pthread_create");

	int active = 0, shown = 0, skipped = 0, result = 0;
	double start = 0, off_sum = 0, off_max = 0, jitter_from = 0;
	struct buf *on_screen = NULL, *before = NULL;
	pthread_mutex_lock(&lock);
	while (!quit) {
		if (window_mode)
			win_input(length);
		else
			keys(consumer, length);
		if (quit || want_open || (seconds > 0 && start > 0 && now() - start >= seconds))
			break;
		/* The window: the bar changed or the window got a new size. While
		 * the film runs, the next frame draws it anyway. */
		int stands = paused || at_end;
		if (window_mode && (want_redraw || (bar_drawn && !bar_shown(stands))) &&
		    (stands || now() - last_present > 0.1)) {
			double t = position();
			struct buf *again = on_screen;
			want_redraw = 0;
			pthread_mutex_unlock(&lock);
			present_window(again, t, length, stands);
			last_present = now();
			pthread_mutex_lock(&lock);
		}

		/* The first and second waiting frame of this part of the film. */
		struct buf *b = NULL, *next = NULL;
		for (int i = 0; i < NBUF; i++) {
			struct buf *c = &bufs[i];
			if (c->state != READY)
				continue;
			if (c->serial != serial) {
				c->state = FREE;
				pthread_cond_broadcast(&cond);
			} else if (!b || c->order < b->order) {
				next = b;
				b = c;
			} else if (!next || c->order < next->order) {
				next = c;
			}
		}
		if (!b) {
			if (video_done && audio_done) {
				/* The window stays, with the last picture. */
				if (!window_mode)
					break;
				if (!at_end)
					want_redraw = 1;
				at_end = 1;
			}
			pthread_mutex_unlock(&lock);
			nap(0.003);
			pthread_mutex_lock(&lock);
			continue;
		}
		/* Without sound the first frame starts the clock. */
		if (clock_serial != serial && as < 0) {
			clock_pts = b->pts;
			clock_at = now();
			clock_serial = serial;
			clock_runs = 1;
		}
		double t = film_time();
		int first = !on_screen || on_screen->serial != b->serial;
		if (!first && (clock_serial != serial || b->pts > t + 0.002)) {
			double wait = clock_serial == serial && !paused ? b->pts - t : 0.01;
			pthread_mutex_unlock(&lock);
			nap(wait < 0.01 ? wait : 0.01);
			pthread_mutex_lock(&lock);
			continue;
		}
		if (!first && next && next->pts <= t) {
			b->state = FREE;
			skipped++;
			pthread_cond_broadcast(&cond);
			continue;
		}
		at_end = 0;
		stands = paused;
		pthread_mutex_unlock(&lock);

		if (window_mode) {
			present_window(b, b->pts, length, stands);
			last_present = now();
			if (!active) {
				active = 1;
				start = now();
			}
		} else if (!active) {
			int ctl = open("/scheme/input/control", O_WRONLY | O_CLOEXEC);
			size_t ev[2] = { 1 /* VT activate */, (size_t)vt };
			if (vt < 0 || ctl < 0 || write(ctl, ev, sizeof(ev)) != sizeof(ev))
				result = fail("activate the VT");
			close(ctl);
			if (drmModeSetCrtc(fd, crtc, black_fb, 0, 0, &conn->connector_id, 1, &mode))
				result = fail("SET_CRTC");
			active = 1;
			start = now();
		}
		if (!window_mode && !result &&
		    drmModeSetPlane(fd, overlay, crtc, b->fb, 0, dx, dy, dw, dh, 0, 0, (uint32_t)width << 16,
				    (uint32_t)height << 16))
			result = fail("SET_PLANE");

		pthread_mutex_lock(&lock);
		if (result)
			break;
		shown++;
		/* How far the picture is from the clock, after the start. */
		if (first) {
			jitter_from = now() + 1;
		} else if (!paused && now() > jitter_from) {
			double off = film_time() - b->pts;
			off = off < 0 ? -off : off;
			off_sum += off;
			if (off > off_max)
				off_max = off;
		}
		if (before)
			before->state = FREE;
		before = on_screen;
		if (before)
			before->state = OLD;
		on_screen = b;
		b->state = SHOWN;
		pthread_cond_broadcast(&cond);
	}
	quit = 1;
	pthread_cond_broadcast(&cond);
	if (paused)
		set_paused(0);
	double took = start > 0 ? now() - start - paused_for : 0;
	pthread_mutex_unlock(&lock);
	pthread_join(tv, NULL);
	pthread_join(td, NULL);
	if (adec)
		pthread_join(ta, NULL);

	if (active && !window_mode)
		drmModeSetPlane(fd, overlay, crtc, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
	if (!result && !shown && !user_quit && !want_open) {
		printf("vidplay: FAIL: no frame was shown\n");
		result = 1;
	}
	if (!result && shown)
		printf("vidplay: PASS: %d of %lld frames shown in %.2f s, %d late, %d skipped, off the clock by %.1f ms "
		       "(at most %.1f ms), %d gaps in the sound, paused for %.1f s\n",
		       shown, (long long)decoded, took, late_drops, skipped, off_sum * 1e3 / shown, off_max * 1e3,
		       underruns, paused_for);
	if (!result && window_mode && converts)
		printf("vidplay: window %dx%d%s: %.1f frames a second, %.1f ms a frame to convert and scale\n", win_w,
		       win_h, fullscreen ? ", full screen" : "", took > 0 ? shown / took : 0, convert_sum * 1e3 / converts);
	if (fd >= 0)
		close(fd);
	if (consumer >= 0)
		close(consumer);
	return result;
}
