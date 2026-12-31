/* A process makes a service of its own that never answers, and ends while calls wait. Every caller must get ENODEV (19): the six that wait and six that call later. */
int fork(void);int pipe(int*);int close(int);int open(const char*,int,...);int usleep(unsigned);void _exit(int);int kill(int,int);int waitpid(int,int*,int);int getpid(void);int printf(const char*,...);int fcntl(int,int,...);
long read(int,void*,unsigned long);long write(int,const void*,unsigned long);long redox_sys_call_v0(unsigned long,void*,unsigned long,unsigned long,const unsigned long*,unsigned long);
long redox_read_v1(unsigned long,void*,unsigned long);long redox_write_v1(unsigned long,const void*,unsigned long);long redox_fsync_v1(unsigned long);long redox_dup_v1(unsigned long,const void*,unsigned long);
static char b[8192];static long s,f;static int w[2];
static const char*nm[6]={"read","page","write","fsync","dup","sendfd"};
static long act(int k){int q[2];long r,d;if(k==0)return redox_read_v1(f,b,100);if(k==1)return redox_read_v1(f,(char*)(((long)b+4095)&~4095L),4096);if(k==2)return redox_write_v1(f,b,10);if(k==3)return redox_fsync_v1(f);if(k==4)return redox_dup_v1(f,"x",1);
pipe(q);d=q[1];r=redox_sys_call_v0(f,&d,8,512|2048,0,0);close(q[1]);if(r==-19&&read(q[0],b,1)!=0)r=-99;return r;}
static void say(int k,int r){int m[3];m[0]=k;m[1]=getpid();m[2]=r;write(w[1],m,12);}
static int serve(void){long n[4];int k;n[0]=n[1]=n[2]=n[3]=0;s=redox_dup_v1(open("/scheme/namespace/scheme-creation-cap",0),"create-scheme",13);if(s<0)return 1;f=redox_dup_v1(s,n,32);if(f<0)return 2;
for(k=0;k<12;k++)if(!fork()){close(s);say(k,1);if(k>5)usleep(1500000);say(k,(int)act(k%6));_exit(0);}usleep(500000);return 0;}
int main(void){int p,t,k,n=0,m[3],st,pid[12],r[12];for(k=0;k<12;k++)pid[k]=r[k]=0;pipe(w);p=fork();if(!p)_exit(serve());
waitpid(p,&st,0);fcntl(w[0],4,0x40000);for(t=0;t<250&&n<12;t++){while(read(w[0],m,12)==12){if(m[2]==1)pid[m[0]]=m[1];else{r[m[0]]=m[2];n++;}}usleep(20000);}
printf("DEAD-SERVICE setup=%d\n",st>>8&255);for(k=0;k<12;k++){if(k%6==0)printf("DEAD-SERVICE %s",k?"later":"open");if(r[k])printf(" %s=%d",nm[k%6],r[k]);else{printf(" %s=waits",nm[k%6]);if(pid[k])kill(pid[k],9);}if(k%6==5)printf("\n");}
printf("DEAD-SERVICE done\n");return 0;}
