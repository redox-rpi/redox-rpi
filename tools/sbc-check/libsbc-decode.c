/* Decodes an SBC stream with Google's libsbc (test oracle for tools/sbc)
 * and writes 16-bit WAV. Unlike libsbc's dsbc it counts the frames
 * sbc_decode rejects (bad header or CRC) and exits 1 if there is one.
 *
 * usage: libsbc-decode <in.sbc> <out.wav>
 */
#include <sbc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

static void put16(FILE *f, unsigned v) { fputc(v & 255, f); fputc(v >> 8, f); }
static void put32(FILE *f, unsigned v) { put16(f, v & 0xffff); put16(f, v >> 16); }

int main(int argc, char **argv)
{
    if (argc != 3) {
        fprintf(stderr, "usage: %s <in.sbc> <out.wav>\n", argv[0]);
        return 2;
    }
    FILE *in = fopen(argv[1], "rb");
    if (!in) { perror(argv[1]); return 2; }
    fseek(in, 0, SEEK_END);
    long size = ftell(in);
    fseek(in, 0, SEEK_SET);
    uint8_t *data = malloc(size);
    if (!data || fread(data, 1, size, in) != (size_t)size) { perror("read"); return 2; }
    fclose(in);

    int16_t *pcm = malloc((size_t)size * 16 * sizeof(int16_t)); /* far more than needed */
    long npcm = 0, frames = 0, errors = 0, off = 0;
    int nch = 0, rate = 0;
    sbc_t sbc;
    sbc_reset(&sbc);
    while (off + SBC_PROBE_SIZE <= size) {
        struct sbc_frame frame;
        if (sbc_probe(data + off, &frame) < 0) { errors++; break; }
        unsigned fsize = sbc_get_frame_size(&frame);
        if (off + fsize > size) break;
        nch = 1 + (frame.mode != SBC_MODE_MONO);
        rate = sbc_get_freq_hz(frame.freq);
        int n = frame.nblocks * frame.nsubbands;
        if (sbc_decode(&sbc, data + off, fsize, &frame, pcm + npcm * nch, nch,
                       pcm + npcm * nch + 1, nch) < 0)
            errors++;
        npcm += n;
        frames++;
        off += fsize;
    }
    if (off != size) errors++;

    FILE *out = fopen(argv[2], "wb");
    if (!out) { perror(argv[2]); return 2; }
    unsigned bytes = (unsigned)(npcm * nch * 2);
    fwrite("RIFF", 1, 4, out); put32(out, 36 + bytes);
    fwrite("WAVEfmt ", 1, 8, out); put32(out, 16); put16(out, 1); put16(out, nch);
    put32(out, rate); put32(out, rate * nch * 2); put16(out, nch * 2); put16(out, 16);
    fwrite("data", 1, 4, out); put32(out, bytes);
    for (long i = 0; i < npcm * nch; i++) put16(out, (uint16_t)pcm[i]);
    fclose(out);
    printf("%ld frames, %ld rejected\n", frames, errors);
    return errors ? 1 : 0;
}
