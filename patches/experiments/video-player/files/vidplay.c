/* vidplay (#1261): a small video player for the console on vc4d.
 *
 *   vidplay [--seconds N] [--no-audio] [--threads N] <file>
 *
 * Keys: space pauses, left and right jump 10 s, q or Esc ends.
 *
 * ffmpeg's libraries decode on the CPU. Each frame goes as YUV 4:2:0 to an
 * overlay plane; the display hardware converts and scales it. Sound goes to
 * /scheme/audio, and its clock sets the pace of the pictures; without sound
 * the system clock does.
 *
 * Threads: demux (file to packet queues), video (decode, copy into display
 * buffers), audio (decode, resample, write), and main (shows frames, keys).
 * Ends with a line "vidplay: PASS: ..." or "vidplay: FAIL: ...".
 */

#include <drm_fourcc.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

#include "libavcodec/avcodec.h"
#include "libavformat/avformat.h"
#include "libavutil/display.h"
#include "libavutil/pixdesc.h"
#include "libswresample/swresample.h"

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

static int fail(const char *what)
{
	printf("vidplay: FAIL: %s (errno %d, %s)\n", what, errno, strerror(errno));
	return 1;
}

static int fail_av(const char *what, int err)
{
	printf("vidplay: FAIL: %s: %s\n", what, av_err2str(err));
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

/* Setup --------------------------------------------------------------- */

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

/* Keys; with the lock held. */
static void keys(int consumer, double length)
{
	struct event ev[16];
	ssize_t n = read(consumer, ev, sizeof(ev));
	for (ssize_t i = 0; i < n / (ssize_t)sizeof(ev[0]); i++) {
		if (ev[i].code != EVENT_KEY || !(ev[i].b >> 8 & 1))
			continue;
		int key = ev[i].b & 0xff;
		if (key == KEY_Q || key == KEY_ESC) {
			quit = 1;
		} else if (key == KEY_SPACE) {
			set_paused(!paused);
		} else if (key == KEY_LEFT || key == KEY_RIGHT) {
			/* While a jump is under way, from where it goes to. */
			double from = seek_to >= 0 ? seek_to : clock_serial != serial ? begin_at : film_time();
			double to = (from > 0 ? from : 0) + (key == KEY_LEFT ? -10 : 10);
			if (length > 0 && to > length - 1)
				to = length - 1;
			if (key == KEY_RIGHT && to <= from)
				continue;
			seek_to = to > 0 ? to : 0;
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
		printf("vidplay: FAIL: no decoder for %s; H.264, HEVC, MPEG-1, 2 and 4, VP8 and VP9 work\n", codec);
		return 0;
	}
	if (par->format != AV_PIX_FMT_YUV420P && par->format != AV_PIX_FMT_YUVJ420P) {
		const AVPixFmtDescriptor *d = av_pix_fmt_desc_get(par->format);
		if (d && d->comp[0].depth > 8)
			printf("vidplay: FAIL: %d-bit video (%s), only 8-bit video is possible\n", d->comp[0].depth, d->name);
		else
			printf("vidplay: FAIL: colour format %s, only 4:2:0 is possible\n", d ? d->name : "unknown");
		return 0;
	}
	if (par->width > 1920 || par->height > 1920) {
		printf("vidplay: FAIL: %dx%d is too large, at most 1920 pixels each way\n", par->width, par->height);
		return 0;
	}
	if (par->width < 16 || par->height < 16) {
		printf("vidplay: FAIL: %dx%d is too small\n", par->width, par->height);
		return 0;
	}
	return 1;
}

int main(int argc, char **argv)
{
	const char *file = NULL;
	int no_audio = 0, threads = 4;
	double seconds = 0;
	setvbuf(stdout, NULL, _IOLBF, 0);
	for (int i = 1; i < argc; i++) {
		if (!strcmp(argv[i], "--no-audio"))
			no_audio = 1;
		else if (!strcmp(argv[i], "--seconds") && i + 1 < argc)
			seconds = atof(argv[++i]);
		else if (!strcmp(argv[i], "--threads") && i + 1 < argc)
			threads = atoi(argv[++i]);
		else if (argv[i][0] != '-' && !file)
			file = argv[i];
		else {
			file = NULL;
			break;
		}
	}
	if (!file) {
		printf("usage: vidplay [--seconds N] [--no-audio] [--threads N] <file>\n"
		       "keys: space pause, left/right 10 s back/forward, q or Esc end\n");
		return 2;
	}

	int err = avformat_open_input(&fmt, file, NULL, NULL);
	if (err >= 0)
		err = avformat_find_stream_info(fmt, NULL);
	if (err == AVERROR_INVALIDDATA) {
		printf("vidplay: FAIL: not a video file this player knows (MP4, MKV, WebM, AVI, MPEG-TS, MPEG-PS)\n");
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
	vq.last = &vq.first;
	aq.last = &aq.first;
	vq.tb = fmt->streams[vs]->time_base;
	if (as >= 0)
		aq.tb = fmt->streams[as]->time_base;

	int consumer = open("/scheme/input/consumer", O_RDWR | O_NONBLOCK | O_CLOEXEC);
	if (consumer < 0)
		return fail("open /scheme/input/consumer");
	int vt = path_number(consumer);
	int fd = openat(consumer, "display", O_RDWR | O_CLOEXEC);
	if (fd < 0)
		return fail("open the display");
	if (drmSetClientCap(fd, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1))
		return fail("DRM_CLIENT_CAP_UNIVERSAL_PLANES");
	drmModeRes *res = drmModeGetResources(fd);
	if (!res || res->count_connectors < 1 || res->count_crtcs < 1)
		return fail("drmModeGetResources");
	drmModeConnector *conn = drmModeGetConnector(fd, res->connectors[0]);
	if (!conn || conn->count_modes < 1)
		return fail("no mode");
	drmModeModeInfo mode = conn->modes[0];
	uint32_t crtc = res->crtcs[0], overlay = find_overlay(fd);
	if (!overlay)
		return fail("no overlay plane (is vc4d the display driver?)");

	/* Fill the screen, keep the picture's shape. */
	int sw = mode.hdisplay, sh = mode.vdisplay;
	double shape = (double)width / height;
	AVRational sar = av_guess_sample_aspect_ratio(fmt, fmt->streams[vs], NULL);
	if (sar.num > 0 && sar.den > 0)
		shape *= av_q2d(sar);
	int dw = sw, dh = (int)(sw / shape + 0.5);
	if (dh > sh) {
		dh = sh;
		dw = (int)(sh * shape + 0.5);
	}
	/* No stripe of a few lines, as with 854x480 on a 16:9 screen. */
	if (sw - dw < sw / 100)
		dw = sw;
	if (sh - dh < sh / 100)
		dh = sh;
	int dx = (sw - dw) / 2, dy = (sh - dh) / 2;

	struct drm_mode_create_dumb cd;
	uint8_t *black;
	uint32_t black_fb;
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

	double length = fmt->duration > 0 ? fmt->duration / (double)AV_TIME_BASE : 0;
	double fps = av_q2d(av_guess_frame_rate(fmt, fmt->streams[vs], NULL));
	if (!(fps > 1 && fps < 200))
		fps = 25;
	printf("vidplay: %s %dx%d, %.2f fps, %.1f s, sound %s, shown at %dx%d+%d+%d\n", vdec->codec->name, width,
	       height, fps, length, adec ? adec->codec->name : "none", dw, dh, dx, dy);

	pthread_t td, tv, ta;
	if (pthread_create(&td, NULL, demux, NULL) || pthread_create(&tv, NULL, video, vdec) ||
	    (adec && pthread_create(&ta, NULL, audio, adec)))
		return fail("pthread_create");

	int active = 0, shown = 0, skipped = 0, result = 0;
	double start = 0, off_sum = 0, off_max = 0, jitter_from = 0;
	struct buf *on_screen = NULL, *before = NULL;
	pthread_mutex_lock(&lock);
	while (!quit) {
		keys(consumer, length);
		if (quit || (seconds > 0 && start > 0 && now() - start >= seconds))
			break;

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
			if (video_done && audio_done)
				break;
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
		pthread_mutex_unlock(&lock);

		if (!active) {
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
		if (!result && drmModeSetPlane(fd, overlay, crtc, b->fb, 0, dx, dy, dw, dh, 0, 0, (uint32_t)width << 16,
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

	if (active)
		drmModeSetPlane(fd, overlay, crtc, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
	if (!result && !shown) {
		printf("vidplay: FAIL: no frame was shown\n");
		result = 1;
	}
	if (!result)
		printf("vidplay: PASS: %d of %lld frames shown in %.2f s, %d late, %d skipped, off the clock by %.1f ms "
		       "(at most %.1f ms), %d gaps in the sound, paused for %.1f s\n",
		       shown, (long long)decoded, took, late_drops, skipped, off_sum * 1e3 / shown, off_max * 1e3,
		       underruns, paused_for);
	close(fd);
	close(consumer);
	return result;
}
