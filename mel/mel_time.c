/* mel.c + fetch trace with a hard cap; prints "pc order addr" per fetch to stderr */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <fcntl.h>
#include <unistd.h>
#include <ctype.h>

uint32_t mem[4096];
int lowercase, col;
long limit;

void run_program(int track);
uint64_t umul(uint32_t x, uint32_t y);
uint64_t udiv(uint32_t x, uint32_t y);
void print_char(int c);
uint32_t read_word(void);
void load_program(char *filename);
char *load_track(char *s);
char *load_word(char *s, uint32_t *p);
char *readfile(char *filename);

int
main(int argc, char *argv[])
{
	limit = atol(argv[1]);
	load_program("bkjck.tx");
	run_program(45);
}

void
run_program(int track)
{
	int addr, counter, order;
	uint32_t acc, w;
	long n = 0;

	counter = 64 * track;

	for (;;) {
		if (n++ >= limit) exit(0);
		w = mem[counter];
		order = w >> 16 & 0xf;
		addr = w >> 2 & 0xfff;
		fprintf(stderr, "%d %d %d\n", counter, order, addr);
		counter = (counter + 1) & 0xfff;

		switch (order) {
		case 0: break;
		case 1: acc = mem[addr]; break;
		case 2: mem[addr] = (mem[addr] & ~0x3ffc) | (acc & 0x3ffc); break;
		case 3: mem[addr] = (mem[addr] & ~0x3ffc) | (((counter + 1) & 0xfff) << 2); break;
		case 4: acc = read_word(); break;
		case 5: acc = (uint32_t) udiv(acc, mem[addr]); break;
		case 6: acc = (uint32_t) umul(acc, mem[addr]); break;
		case 7: acc = (uint32_t) (umul(acc, mem[addr]) >> 31); break;
		case 8: print_char(addr >> 6); break;
		case 9: acc &= mem[addr]; break;
		case 10: counter = addr; break;
		case 11: if (acc & 0x80000000) counter = addr; break;
		case 12: mem[addr] = acc & 0xfffffffe; break;
		case 13: mem[addr] = acc & 0xfffffffe; acc = 0; break;
		case 14: acc += mem[addr]; break;
		case 15: acc += (mem[addr] ^ 0xfffffffe) + 2; break;
		}
	}
}

uint64_t umul(uint32_t x, uint32_t y) { return (uint64_t) x * y; }
uint64_t udiv(uint32_t x, uint32_t y) { return ((uint64_t) x << 31) / y; }

int ptab[128] = {
	0,	0,	'Z',	'z',	')',	'0',	' ',	' ',
	0,	0,	'B',	'b',	'L',	'1',	'_',	'-',
	0,	0,	'Y',	'y',	'*',	'2',	'=',	'+',
	0,	0,	'R',	'r',	'"',	'3',	':',	';',
	'\n',	'\n',	'I',	'i',	0,	'4',	'?',	'/',
	'\b',	'\b',	'D',	'd',	'%',	'5',	']',	'.',
	'\t',	'\t',	'N',	'n',	'$',	'6',	'[',	',',
	0,	0,	'M',	'm',	0,	'7',	'V',	'v',
	0,	0,	'P',	'p',	0,	'8',	'O',	'o',
	0,	0,	'E',	'e',	'(',	'9',	'X',	'x',
	0,	0,	'U',	'u',	'F',	'f',	0,	0,
	0,	0,	'T',	't',	'G',	'g',	0,	0,
	0,	0,	'H',	'h',	'J',	'j',	0,	0,
	0,	0,	'C',	'c',	'K',	'k',	0,	0,
	0,	0,	'A',	'a',	'Q',	'q',	0,	0,
	0,	0,	'S',	's',	'W',	'w',	0,	0,
};

void print_char(int c)
{
	if (c == 4) { lowercase = 1; return; }
	if (c == 8) { lowercase = 0; return; }
	c = ptab[2 * c + lowercase];
	switch (c) {
	case 0: break;
	case '\b': putchar('\b'); if (col) col--; break;
	case '\t': do putchar(' '); while (++col % 15); break;
	case '\n': putchar('\n'); col = 0; break;
	default: putchar(c); col++; break;
	}
}

int rtab[128] = {
	0,	0,	0,	0,	0,	0,	0,	0,
	20,	24,	16,	0,	0,	0,	0,	0,
	0,	0,	0,	0,	0,	0,	0,	0,
	0,	0,	0,	0,	0,	0,	0,	0,
	3,	0,	14,	0,	26,	22,	0,	0,
	38,	2,	10,	11,	27,	7,	23,	19,
	2,	6,	10,	14,	18,	22,	26,	30,
	34,	38,	15,	15,	0,	11,	0,	19,
	0,	57,	5,	53,	21,	37,	42,	46,
	49,	17,	50,	54,	6,	29,	25,	35,
	33,	58,	13,	61,	45,	41,	31,	62,
	39,	9,	1,	27,	0,	23,	0,	7,
	0,	57,	5,	53,	21,	37,	42,	46,
	49,	17,	50,	54,	6,	29,	25,	35,
	33,	58,	13,	61,	45,	41,	31,	62,
	39,	9,	1,	0,	0,	0,	0,	0,
};

uint32_t read_word(void)
{
	uint32_t w;
	char buf[6], *s;
	if (fgets(buf, sizeof buf, stdin) == NULL) { buf[0] = '\n'; buf[1] = 0; }
	col = 0;
	s = buf;
	w = 0;
	while (*s && *s != '\n')
		w = w << 6 | rtab[*s++ & 0x7f];
	return w;
}

char *load_track(char *s)
{
	int i, k;
	uint32_t c = 0, w;
	while (isspace(*s)) s++;
	if (*s == 0) return s;
	if (*s++ != 'v') exit(1);
	s = load_word(s, &w);
	k = 64 * (w >> 8 & 0x3f);
	for (i = 0; i < 64; i++) {
		s = load_word(s, &w);
		mem[k++] = w;
		c += w & 0x7ffffffe;
		c += c >> 29;
		c &= 0x3ffffffe;
	}
	s = load_word(s, &w);
	if (c ^ w) printf("checksum error\n");
	return s;
}

char *load_word(char *s, uint32_t *p)
{
	int c;
	uint32_t w = 0;
	while (isspace(*s)) s++;
	while (*s != '\'') {
		c = *s++;
		w <<= 4;
		switch (c) {
		case 'l': w |= 1; break;
		case '0': case '2': case '3': case '4': case '5':
		case '6': case '7': case '8': case '9':
			w |= c - '0'; break;
		case 'f': w |= 0xa; break;
		case 'g': w |= 0xb; break;
		case 'j': w |= 0xc; break;
		case 'k': w |= 0xd; break;
		case 'q': w |= 0xe; break;
		case 'w': w |= 0xf; break;
		default: exit(1);
		}
	}
	*p = w;
	return s + 1;
}

char *readfile(char *filename)
{
	int fd, n;
	char *buf;
	off_t t;
	fd = open(filename, 0);
	if (fd < 0) return NULL;
	t = lseek(fd, 0, SEEK_END);
	if (lseek(fd, 0, SEEK_SET)) { close(fd); return NULL; }
	n = (int) t;
	buf = malloc(n + 1);
	if (read(fd, buf, n) != n) { close(fd); free(buf); return NULL; }
	close(fd);
	buf[n] = '\0';
	return buf;
}

void
load_program(char *filename)
{
	char *buf, *s;
	buf = readfile(filename);
	if (buf == NULL) exit(1);
	s = buf;
	while (*s)
		s = load_track(s);
	free(buf);
}
