/* gles-tex (#664): textures and the depth test in OpenGL ES 2.0, off-screen
 * through EGL's surfaceless platform, for Mesa's vc4 driver with v3d21d.
 *
 * A 64x64 RGBA texture with a depth renderbuffer, cleared to black and
 * depth 1, gets two passes; each pass ends with glReadPixels, so each is a
 * job of its own:
 *
 *   A: a full-size quad at depth 0.5, textured with an 8x8 texture whose
 *      texels all differ (nearest filtering: each texel covers 8x8
 *      pixels); then a yellow quad over the left half at depth 0.25.
 *   B: no clear, so the job loads the colour and the depth of pass A.
 *      A magenta quad over the top half at depth 0.9 (behind everything:
 *      it must not show) and a cyan quad over the bottom half at depth
 *      0.4 (in front of the texture, behind the yellow).
 *
 * Expected after A: the left half yellow, the right half the texture.
 * After B: the same, but the bottom right quarter cyan. Every pixel is
 * compared with the expected colour. All edges lie on pixel boundaries
 * and all texel centres are clear of them, so every renderer must give the
 * same pixels. The pixels after B are hashed (FNV-1a); the hash must match
 * Mesa's software renderer (LIBGL_ALWAYS_SOFTWARE=1).
 *
 *   gles-tex [frames]       default 10
 *
 * Prints "gles-tex: PASS: ..." or "gles-tex: FAIL: ..." and exits 0 or 1.
 */

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES2/gl2.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define SIZE 64
#define TEXELS 8

static int fail(const char *what)
{
	printf("gles-tex: FAIL: %s (EGL error 0x%x, GL error 0x%x)\n", what,
	       eglGetError(), glGetError());
	return 1;
}

static GLuint program(const char *vs_src, const char *fs_src)
{
	const char *srcs[2] = { vs_src, fs_src };
	const GLenum types[2] = { GL_VERTEX_SHADER, GL_FRAGMENT_SHADER };
	GLuint prog = glCreateProgram();
	for (int i = 0; i < 2; i++) {
		GLuint s = glCreateShader(types[i]);
		GLint ok = 0;
		glShaderSource(s, 1, &srcs[i], NULL);
		glCompileShader(s);
		glGetShaderiv(s, GL_COMPILE_STATUS, &ok);
		if (!ok) {
			char log[512] = "";
			glGetShaderInfoLog(s, sizeof(log), NULL, log);
			printf("gles-tex: shader: %s\n", log);
			return 0;
		}
		glAttachShader(prog, s);
	}
	glBindAttribLocation(prog, 0, "pos");
	glBindAttribLocation(prog, 1, "uv");
	glLinkProgram(prog);
	GLint linked = 0;
	glGetProgramiv(prog, GL_LINK_STATUS, &linked);
	return linked ? prog : 0;
}

static double now_ms(void)
{
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return ts.tv_sec * 1e3 + ts.tv_nsec / 1e6;
}

/* Texel (tx, ty), row 0 at the bottom: all 64 differ. */
static void texel(int tx, int ty, uint8_t *p)
{
	p[0] = tx * 36;
	p[1] = ty * 36;
	p[2] = (tx ^ ty) & 1 ? 255 : 0;
	p[3] = 255;
}

static void set(uint8_t *p, uint8_t r, uint8_t g, uint8_t b)
{
	p[0] = r;
	p[1] = g;
	p[2] = b;
	p[3] = 255;
}

/* The expected pixel (x, y), y = 0 at the bottom, after pass A or B. */
static void expected(int x, int y, int pass_b, uint8_t *p)
{
	if (x < SIZE / 2)
		set(p, 255, 255, 0);
	else if (pass_b && y < SIZE / 2)
		set(p, 0, 255, 255);
	else
		texel(x / (SIZE / TEXELS), y / (SIZE / TEXELS), p);
}

static int check(const uint8_t *px, int pass_b, int frame)
{
	int wrong = 0, first = -1;
	for (int i = 0; i < SIZE * SIZE; i++) {
		uint8_t want[4];
		expected(i % SIZE, i / SIZE, pass_b, want);
		if (memcmp(&px[i * 4], want, 4) != 0) {
			if (first < 0)
				first = i;
			wrong++;
		}
	}
	if (wrong) {
		uint8_t want[4];
		expected(first % SIZE, first / SIZE, pass_b, want);
		printf("gles-tex: FAIL: frame %d, pass %c: %d of %d pixels wrong; first (%d,%d) is %02x%02x%02x%02x, want %02x%02x%02x%02x\n",
		       frame, pass_b ? 'B' : 'A', wrong, SIZE * SIZE, first % SIZE, first / SIZE,
		       px[first * 4], px[first * 4 + 1], px[first * 4 + 2], px[first * 4 + 3],
		       want[0], want[1], want[2], want[3]);
	}
	return wrong;
}

/* A quad from (x0, y0) to (x1, y1) in normalised coordinates at depth z
 * (-1 to 1), texture coordinates 0 to 1 over it. */
static void quad(float x0, float y0, float x1, float y1, float z)
{
	const GLfloat pos[] = { x0, y0, z, x1, y0, z, x0, y1, z, x1, y1, z };
	static const GLfloat uv[] = { 0, 0, 1, 0, 0, 1, 1, 1 };
	glVertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, 0, pos);
	glVertexAttribPointer(1, 2, GL_FLOAT, GL_FALSE, 0, uv);
	glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
}

int main(int argc, char **argv)
{
	int frames = argc > 1 ? atoi(argv[1]) : 10;
	if (frames < 1)
		frames = 1;
	setvbuf(stdout, NULL, _IONBF, 0);

	PFNEGLGETPLATFORMDISPLAYEXTPROC get_display =
		(PFNEGLGETPLATFORMDISPLAYEXTPROC)eglGetProcAddress("eglGetPlatformDisplayEXT");
	if (!get_display)
		return fail("no eglGetPlatformDisplayEXT");
	EGLDisplay dpy = get_display(EGL_PLATFORM_SURFACELESS_MESA, EGL_DEFAULT_DISPLAY, NULL);
	EGLint major = 0, minor = 0;
	if (dpy == EGL_NO_DISPLAY || !eglInitialize(dpy, &major, &minor))
		return fail("eglInitialize on the surfaceless platform");
	printf("gles-tex: EGL %d.%d, %s\n", major, minor, eglQueryString(dpy, EGL_VENDOR));
	if (!eglBindAPI(EGL_OPENGL_ES_API))
		return fail("eglBindAPI");
	static const EGLint config_attribs[] = {
		EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
		EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
		EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8,
		EGL_NONE,
	};
	EGLConfig config;
	EGLint n = 0;
	if (!eglChooseConfig(dpy, config_attribs, &config, 1, &n) || n < 1)
		return fail("eglChooseConfig");
	static const EGLint context_attribs[] = { EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE };
	EGLContext ctx = eglCreateContext(dpy, config, EGL_NO_CONTEXT, context_attribs);
	if (ctx == EGL_NO_CONTEXT)
		return fail("eglCreateContext");
	if (!eglMakeCurrent(dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, ctx))
		return fail("eglMakeCurrent without a surface");
	const char *renderer = (const char *)glGetString(GL_RENDERER);
	printf("gles-tex: GL_RENDERER %s, GL_VERSION %s\n", renderer,
	       (const char *)glGetString(GL_VERSION));

	/* The render target: an RGBA texture and a depth renderbuffer. */
	GLuint target, depth, fbo;
	glGenTextures(1, &target);
	glBindTexture(GL_TEXTURE_2D, target);
	glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, SIZE, SIZE, 0, GL_RGBA, GL_UNSIGNED_BYTE, NULL);
	glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
	glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
	glGenRenderbuffers(1, &depth);
	glBindRenderbuffer(GL_RENDERBUFFER, depth);
	glRenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH_COMPONENT16, SIZE, SIZE);
	glGenFramebuffers(1, &fbo);
	glBindFramebuffer(GL_FRAMEBUFFER, fbo);
	glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, target, 0);
	glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, depth);
	if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
		return fail("framebuffer incomplete");

	/* The 8x8 texture that gets sampled. */
	static uint8_t texels[TEXELS * TEXELS * 4];
	for (int ty = 0; ty < TEXELS; ty++)
		for (int tx = 0; tx < TEXELS; tx++)
			texel(tx, ty, &texels[(ty * TEXELS + tx) * 4]);
	GLuint tex;
	glGenTextures(1, &tex);
	glBindTexture(GL_TEXTURE_2D, tex);
	glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, TEXELS, TEXELS, 0, GL_RGBA, GL_UNSIGNED_BYTE, texels);
	glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
	glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
	glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
	glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);

	GLuint textured = program("attribute vec3 pos;\n"
				  "attribute vec2 uv;\n"
				  "varying vec2 v;\n"
				  "void main() { v = uv; gl_Position = vec4(pos, 1.0); }\n",
				  "precision mediump float;\n"
				  "uniform sampler2D tex;\n"
				  "varying vec2 v;\n"
				  "void main() { gl_FragColor = texture2D(tex, v); }\n");
	GLuint flat = program("attribute vec3 pos;\n"
			      "void main() { gl_Position = vec4(pos, 1.0); }\n",
			      "precision mediump float;\n"
			      "uniform vec4 color;\n"
			      "void main() { gl_FragColor = color; }\n");
	if (!textured || !flat)
		return fail("shader compile or link");
	GLint color = glGetUniformLocation(flat, "color");
	glUseProgram(textured);
	glUniform1i(glGetUniformLocation(textured, "tex"), 0);
	glEnableVertexAttribArray(0);
	glViewport(0, 0, SIZE, SIZE);
	glEnable(GL_DEPTH_TEST);
	glDepthFunc(GL_LESS);

	static uint8_t px[SIZE * SIZE * 4];
	uint32_t hash = 0;
	double start = now_ms();
	for (int f = 0; f < frames; f++) {
		/* Pass A. Depth z maps to (z + 1) / 2. */
		glClearColor(0.0f, 0.0f, 0.0f, 1.0f);
		glClearDepthf(1.0f);
		glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
		glUseProgram(textured);
		glActiveTexture(GL_TEXTURE0);
		glBindTexture(GL_TEXTURE_2D, tex);
		glEnableVertexAttribArray(1);
		quad(-1, -1, 1, 1, 0.0f);
		glDisableVertexAttribArray(1);
		glUseProgram(flat);
		glUniform4f(color, 1.0f, 1.0f, 0.0f, 1.0f);
		quad(-1, -1, 0, 1, -0.5f);
		memset(px, 0x55, sizeof(px));
		glReadPixels(0, 0, SIZE, SIZE, GL_RGBA, GL_UNSIGNED_BYTE, px);
		if (glGetError() != GL_NO_ERROR)
			return fail("glReadPixels after pass A");
		if (check(px, 0, f))
			return 1;

		/* Pass B: no clear. */
		glUniform4f(color, 1.0f, 0.0f, 1.0f, 1.0f);
		quad(-1, 0, 1, 1, 0.8f);
		glUniform4f(color, 0.0f, 1.0f, 1.0f, 1.0f);
		quad(-1, -1, 1, 0, -0.2f);
		memset(px, 0x55, sizeof(px));
		glReadPixels(0, 0, SIZE, SIZE, GL_RGBA, GL_UNSIGNED_BYTE, px);
		if (glGetError() != GL_NO_ERROR)
			return fail("glReadPixels after pass B");
		if (check(px, 1, f))
			return 1;
		if (f == 0) {
			hash = 2166136261u;
			for (size_t i = 0; i < sizeof(px); i++)
				hash = (hash ^ px[i]) * 16777619u;
		}
	}
	double ms = now_ms() - start;
	printf("gles-tex: PASS: %s, %d of %d frames right (texture, depth test, colour and depth kept between jobs), hash %08x, %.2f ms per frame\n",
	       renderer, frames, frames, hash, ms / frames);
	eglMakeCurrent(dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
	eglDestroyContext(dpy, ctx);
	eglTerminate(dpy);
	return 0;
}
