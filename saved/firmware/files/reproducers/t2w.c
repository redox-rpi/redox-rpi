int printf(const char*,...);int fork(void);int pause(void);int usleep(unsigned);void _exit(int);int kill(int,int);int waitpid(int,int*,int);
int pthread_create(void*,void*,void*(*)(void*),void*);int pthread_join(unsigned long,void**);void*mmap(void*,unsigned long,int,int,int,long);int munmap(void*,unsigned long);
int open(const char*,int,...);long read(int,void*,unsigned long);long write(int,const void*,unsigned long);int close(int);int pipe(int*);int socket(int,int,int);
int clock_gettime(int,void*);void*memset(void*,int,unsigned long);int execl(const char*,const char*,...);int ftruncate(int,long);int sched_yield(void);
int fflush(void*);
long rawcall(long,long,long,long,long,long);
__asm__(".globl rawcall;rawcall: mov x8,x5; .long 0xd4000001; ret");
struct ts{long s;int n;int pad;};static double now(void){struct ts t;clock_gettime(4,&t);return t.s+t.n/1e9;}
static volatile int go,stop;static char*volatile P;static int D;
static void*un(void*a){while(!stop){if(go){for(volatile int i=0;i<D;i++);munmap(P,64*4096);go=0;}}return 0;}
int main(void){unsigned long t;int fd[2];pipe(fd);int f=socket(1,2,0);pthread_create(&t,0,un,0);
for(int fl=0;fl<2;fl++){int left=0,calls=0,bad=0;char c;for(int n=0;n<1500;n++){long m[3]={3,7,0};P=mmap(0,64*4096,3,34,-1,0);char*p=P;D=(n%100)*200;go=1;long r=rawcall(f,(long)p,64*4096,(fl?0:1024)|3,(long)m,0x2300CA11);while(go);calls++;if(r<0)bad++;int hit=0;for(int i=0;i<64;i++)if(write(fd[1],p+i*4096,1)==1){read(fd[0],&c,1);hit++;}if(hit)left++;}
printf("T2 %s calls=%d errors=%d calls_with_pages_left_mapped_after_munmap=%d\n",fl?"none":"read",calls,bad,left);fflush(0);}
stop=1;pthread_join(t,0);return 0;}
