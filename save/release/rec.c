#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/uio.h>
#include <unistd.h>
static int lg=-1; static const char *tgt;
static void rec(int fd,const void*b,ssize_t n,int64_t o){ ssize_t(*w)(int,const void*,size_t)=dlsym(RTLD_NEXT,"write"); if(n<=0)return; if(!tgt)tgt=getenv("REC_T"); char l[64],p[4096]; 
 int k=0; memcpy(l,"/proc/self/fd/",14); char t[12]; int i=0,f=fd; do t[i++]='0'+f%10; while(f/=10); while(i)l[14+k++]=t[--i]; l[14+k]=0; ssize_t r=readlink(l,p,4095); if(r<0)return; p[r]=0; if(strcmp(p,tgt))return;
 if(lg<0)lg=open(getenv("REC_L"),O_WRONLY|O_CREAT|O_APPEND,0600); int64_t h[2]={o,n}; w(lg,h,16); w(lg,b,n);}
ssize_t write(int fd,const void*b,size_t n){ ssize_t(*w)(int,const void*,size_t)=dlsym(RTLD_NEXT,"write"); int64_t o=lseek(fd,0,SEEK_CUR); ssize_t r=w(fd,b,n); if(o>=0)rec(fd,b,r,o); return r;}
ssize_t pwrite64(int fd,const void*b,size_t n,off64_t o){ ssize_t(*w)(int,const void*,size_t,off64_t)=dlsym(RTLD_NEXT,"pwrite64"); ssize_t r=w(fd,b,n,o); rec(fd,b,r,o); return r;}
ssize_t pwrite(int fd,const void*b,size_t n,off_t o){ return pwrite64(fd,b,n,o);}
