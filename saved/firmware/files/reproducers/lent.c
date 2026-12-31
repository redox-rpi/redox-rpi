/* #1216: a thread unmaps the 4 pages of a read() while the service has the call. */
int fork(void);int pipe(int*);int close(int);int open(const char*,int,...);void _exit(int);unsigned alarm(unsigned);int waitpid(int,int*,int);int printf(const char*,...);int fflush(void*);
long read(int,void*,unsigned long);long write(int,const void*,unsigned long);void*mmap(void*,unsigned long,int,int,int,long);int munmap(void*,unsigned long);void*memcpy(void*,const void*,unsigned long);void*memset(void*,int,unsigned long);
int pthread_create(void*,void*,void*(*)(void*),void*);int pthread_join(unsigned long,void**);long redox_read_v1(unsigned long,void*,unsigned long);long redox_dup_v1(unsigned long,const void*,unsigned long);
static int a[2],b[2],t[2];static char*p;
static void*un(void*x){char c;read(a[0],&c,1);munmap(p,16384);write(b[1],&c,1);return 0;}
static void serve(int s){unsigned char q[64],r[16];char*m;long v;char c=0;while(read(s,q,64)==64){if(q[0]==27||q[0]==3)return;if(q[1]&1)continue;memset(r,0,16);memcpy(r+4,q+4,4);v=0;
if(q[0]==5){memcpy(&m,q+16,8);memcpy(&v,q+24,8);write(a[1],&c,1);read(b[0],&c,1);memset(m,85,v);}memcpy(r+8,&v,8);write(s,r,16);}}
int main(void){long n[4],s,f,r;unsigned long h;int i,k,st,left=0,bad=0;char c=0;memset(n,0,32);pipe(a);pipe(b);pipe(t);s=redox_dup_v1(open("/scheme/namespace/scheme-creation-cap",0x10000),"create-scheme",13);f=redox_dup_v1(s,n,32);if(f<0)return 1;k=fork();
if(!k){close(s);alarm(20);for(i=0;i<50;i++){p=mmap(0,16384,3,34,-1,0);pthread_create(&h,0,un,0);r=redox_read_v1(f,p,16384);pthread_join(h,0);if(r!=16384&&r!=-14)bad++;for(k=0;k<4;k++)if(write(t[1],p+k*4096,1)==1){read(t[0],&c,1);left++;}}
printf("LENT unmapped calls=%d bad=%d pages-left=%d\n",i,bad,left);bad=0;for(i=0;i<50;i++){p=mmap(0,16384,3,34,-1,0);write(b[1],&c,1);r=redox_read_v1(f,p,16384);read(a[0],&c,1);if(r!=16384||p[0]!=85||p[16383]!=85)bad++;munmap(p,16384);}
printf("LENT normal calls=%d bad=%d\n",i,bad);fflush(0);_exit(0);}
close(f);serve(s);waitpid(k,&st,0);printf("LENT done %d\n",st);return 0;}
