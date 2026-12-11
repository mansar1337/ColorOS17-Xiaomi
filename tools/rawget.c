// Raw binder client: hwsm get + IBase verification calls, dumps replies.
// Usage: rawget [fqName] [instance]   (defaults: biometrics fingerprint)
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <stdlib.h>
typedef uint64_t u64; typedef uint32_t u32;
struct btd { union { u32 handle; u64 ptr; } target; u64 cookie; u32 code; u32 flags; int32_t sender_pid; u32 sender_euid; u64 data_size; u64 offsets_size; union { struct { u64 buffer; u64 offsets; } ptr; uint8_t buf[8]; } data; };
struct btdsg { struct btd td; u64 buffers_size; };
struct bwr { u64 write_size, write_consumed, write_buffer, read_size, read_consumed, read_buffer; };
static int fd; static uint8_t *rb,*wb; static uint8_t *mmabase;
static int wr(struct bwr *b){ return ioctl(fd,0xC0306201U,b); }
static void put32(uint8_t*d,size_t o,uint32_t v){memcpy(d+o,&v,4);}
static void put64(uint8_t*d,size_t o,uint64_t v){memcpy(d+o,&v,8);}
static u64 get64(uint8_t*d,size_t o){u64 v;memcpy(&v,d+o,8);return v;}
static u32 get32(uint8_t*d,size_t o){u32 v;memcpy(&v,d+o,4);return v;}

static uint8_t* txn(u32 handle, u32 code, uint8_t* data, u64 dsize, u64* offs, u64 offcount, u64 bufsize, u64* outSize, struct btd* rtrOut){
 memset(wb,0,4096); size_t wp=0;
 u32 cmd = bufsize? 0x40486311U : 0x40406300U;
 memcpy(wb+wp,&cmd,4); wp+=4;
 struct btdsg sg; memset(&sg,0,sizeof(sg));
 sg.td.target.handle=handle; sg.td.code=code; sg.td.flags=0;
 sg.td.data_size=dsize; sg.td.data.ptr.buffer=(u64)data; sg.td.data.ptr.offsets=(u64)offs; sg.td.offsets_size=offcount*8;
 sg.buffers_size=bufsize;
 if(bufsize){ memcpy(wb+wp,&sg,sizeof(sg)); wp+=sizeof(sg);} else { memcpy(wb+wp,&sg.td,sizeof(sg.td)); wp+=sizeof(sg.td);}
 struct bwr b={0}; b.read_size=1<<20; b.read_buffer=(u64)rb; b.write_size=wp; b.write_buffer=(u64)wb;
 if(wr(&b)<0){perror("wr");return NULL;}
 for(int iter=0;iter<200;iter++){
   size_t rpos=0, rsize=b.read_consumed;
   while(rpos+4<=rsize){
     u32 rc=get32(rb,rpos); rpos+=4;
     if(rc==0x80407203U){
       struct btd rtr; memcpy(&rtr,rb+rpos,sizeof(rtr)); rpos+=sizeof(rtr);
       if(rtrOut) *rtrOut=rtr;
       if(outSize) *outSize=rtr.data_size;
       u64 raw=rtr.data.ptr.buffer;
       u64 off1=(raw&0x00ffffffffffffffULL)-((u64)rb&0x00ffffffffffffffULL);
       if(off1+rtr.data_size<=(1<<20)) return rb+off1;
       if(mmabase){ u64 off2=(raw&0x00ffffffffffffffULL)-((u64)mmabase&0x00ffffffffffffffULL); if(off2+rtr.data_size<=(1<<20)) return mmabase+off2; }
       return NULL;
     }
     if(rc==0x7211U){ printf("  FAILED_REPLY\n"); return NULL; }
     if(rc==0x720cU||rc==0x7206U||rc==0x7214U) continue;
     if(rc==0x80407202U||rc==0x80487202U){
       struct btd itr; memcpy(&itr,rb+rpos,sizeof(itr)); rpos+=sizeof(itr);
       if(rc==0x80487202U) rpos+=8;
       memset(wb,0,4096); size_t wp2=0; u32 c=0x40406301U; memcpy(wb+wp2,&c,4); wp2+=4;
       struct btd rr; memset(&rr,0,sizeof(rr)); rr.target.ptr=itr.target.ptr; rr.cookie=itr.cookie;
       memcpy(wb+wp2,&rr,sizeof(rr)); wp2+=sizeof(rr);
       struct bwr b2={0}; b2.read_size=1<<20; b2.read_buffer=(u64)rb; b2.write_size=wp2; b2.write_buffer=(u64)wb; wr(&b2);
       continue;
     }
     rpos += (rc>>16)&0x3fffU;
   }
   memset(&b,0,sizeof(b)); b.read_size=1<<20; b.read_buffer=(u64)rb; b.write_size=0; b.write_buffer=(u64)wb;
   if(wr(&b)<0) return NULL;
   if(b.read_consumed==0) break;
 }
 return NULL;
}

struct strhdr { const char* ptr; uint32_t size; uint8_t owns; uint8_t pad[3]; };
static struct strhdr* hdrpool[64]; static int hdrn=0;
static void append_str(uint8_t* d, size_t* pos, const char* s, u64* offs, int* noff, u64* bufsz){
 size_t len=strlen(s);
 struct strhdr* h=malloc(sizeof(*h)); hdrpool[hdrn++]=h;
 h->ptr=s; h->size=len; h->owns=0; memset(h->pad,0,3);
 size_t hdrIdx=*noff;
 put32(d,*pos,0x70742a85U); put32(d,*pos+4,0);
 put64(d,*pos+8,(u64)h); put64(d,*pos+16,16);
 put64(d,*pos+24,0); put64(d,*pos+32,0);
 offs[(*noff)++]=*pos; *bufsz += 16;
 *pos+=40;
 put32(d,*pos,0x70742a85U); put32(d,*pos+4,1);
 put64(d,*pos+8,(u64)s); put64(d,*pos+16,len+1);
 put64(d,*pos+24,hdrIdx); put64(d,*pos+32,0);
 offs[(*noff)++]=*pos; *bufsz += (len+1+7)&~7ULL;
 *pos+=40;
}
static void dumphex(const char* label, uint8_t* p, u64 n){
 printf("%s len=%llu: ",label,(unsigned long long)n);
 for(u64 i=0;i<n&&i<200;i++) printf("%02x",p[i]);
 printf("\n"); fflush(stdout);
}
static int do_dump(void){
 uint8_t* d2=calloc(1,256); size_t p2=0;
 const char* tok="android.hidl.manager@1.0::IServiceManager";
 size_t bl=strlen(tok)+1; memcpy(d2+p2,tok,bl); p2+=(bl+3)&~3ULL;
 u64 rs2=0; struct btd rt2;
 uint8_t* rp=txn(0,7,d2,p2,NULL,0,0,&rs2,&rt2);
 printf("debugDump reply size=%llu\n",(unsigned long long)rs2);
 if(rp) dumphex("dump",rp,rs2);
 if(rp && rs2>=44){
   // Parse vec<InstanceDebugInfo>: vecHdr PTR@4, vecData PTR@44
   uint8_t* vecHdrPtr = (uint8_t*)(uintptr_t)get64(rp,12);
   uint8_t* vecDataPtr = (uint8_t*)(uintptr_t)get64(rp,52);
   uint32_t n = get32(vecHdrPtr,8);
   uint32_t dlen = get32(rp,60);
   uint32_t stride = n ? dlen/n : 0;
   printf("instances=%u vecDataLen=%u stride=%u\n", n, dlen, stride);
   for(uint32_t i=0;i<n && i<400;i++){
     uint8_t* elem = vecDataPtr + i*stride;
     uint64_t sp = get64(elem,0);
     uint32_t slen = get32(elem,8);
     if(slen<200 && sp){
       char tmp[256]; memcpy(tmp,(void*)(uintptr_t)sp,slen<255?slen:255); tmp[slen<255?slen:255]=0;
       printf("INST %u w16=%d w20=%d w24=%d w28=%d w32=%d w36=%d w40=%d w44=%d name=%s\n", i, (int)get32(elem,16), (int)get32(elem,20), (int)get32(elem,24), (int)get32(elem,28), (int)get32(elem,32), (int)get32(elem,36), (int)get32(elem,40), (int)get32(elem,44), tmp);
     }
   }
   fflush(stdout);
 }
 return 0;
}
static int do_transport(const char* fqname, const char* inst){
 uint8_t* data=calloc(1,4096); size_t pos=0; u64 offs[16]; int noff=0; u64 bufsz=0;
 const char* tok="android.hidl.manager@1.0::IServiceManager";
 size_t tl=strlen(tok)+1; memcpy(data+pos,tok,tl); pos+=(tl+3)&~3ULL;
 append_str(data,&pos,fqname,offs,&noff,&bufsz);
 if(inst) append_str(data,&pos,inst,offs,&noff,&bufsz);
 u64 rsize=0; struct btd rtr;
 uint8_t* rep=txn(0,3,data,pos,offs,noff,bufsz,&rsize,&rtr);
 if(!rep){ printf("transport %s: no reply\n",fqname); return 1; }
 printf("transport %s: size=%llu status=%d val=%d\n", fqname, (unsigned long long)rsize,
        rsize>=4?(int32_t)get32(rep,0):-999, rsize>=8?(int32_t)get32(rep,4):-999);
 return 0;
}
static int do_list(void){
 uint8_t* d2=calloc(1,256); size_t p2=0;
 const char* tok="android.hidl.manager@1.0::IServiceManager";
 size_t bl=strlen(tok)+1; memcpy(d2+p2,tok,bl); p2+=(bl+3)&~3ULL;
 u64 rs2=0; struct btd rt2;
 uint8_t* rp=txn(0,4,d2,p2,NULL,0,0,&rs2,&rt2);
 if(!rp){ printf("list: no reply\n"); return 1; }
 printf("list size=%llu status=%d\n",(unsigned long long)rs2,(int32_t)get32(rp,0));
 if(rs2<44) return 0;
 uint8_t* vecHdrPtr=(uint8_t*)(uintptr_t)get64(rp,12);
 uint8_t* vecDataPtr=(uint8_t*)(uintptr_t)get64(rp,52);
 uint32_t n=get32(vecHdrPtr,8);
 printf("count=%u\n",n);
 for(uint32_t i=0;i<n;i++){
   uint8_t* elem=vecDataPtr+i*16;
   uint64_t sp=get64(elem,0); uint32_t slen=get32(elem,8);
   if(sp && slen<300){ char tmp[300]; memcpy(tmp,(void*)(uintptr_t)sp,slen); tmp[slen]=0; printf("KEY %s\n",tmp); }
 }
 return 0;
}
static int do_auth(const char* fqname){
 // get handle first (reuse main get flow inline)
 uint8_t* data=calloc(1,4096); size_t pos=0; u64 offs[16]; int noff=0; u64 bufsz=0;
 const char* tok="android.hidl.manager@1.0::IServiceManager";
 size_t tl=strlen(tok)+1; memcpy(data+pos,tok,tl); pos+=(tl+3)&~3ULL;
 append_str(data,&pos,fqname,offs,&noff,&bufsz);
 append_str(data,&pos,"default",offs,&noff,&bufsz);
 u64 rsize=0; struct btd rtr;
 uint8_t* rep=txn(0,1,data,pos,offs,noff,bufsz,&rsize,&rtr);
 if(!rep || rsize<12){ printf("auth: get failed\n"); return 1; }
 u32 handle=(u32)get64(rep,12);
 printf("auth handle=%u\n",handle);
 const char* btok="android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint";
 // authenticate: token + u64 opId + u32 gid
 uint8_t* d2=calloc(1,1024); size_t p2=0;
 size_t bl=strlen(btok)+1; memcpy(d2+p2,btok,bl); p2+=(bl+3)&~3ULL;
 put64(d2,p2,0x1122334455667788ULL); p2+=8;
 put32(d2,p2,0); p2+=4;
 u64 rs2=0; struct btd rt2;
 uint8_t* rp=txn(handle,10,d2,p2,NULL,0,0,&rs2,&rt2);
 printf("authenticate reply=%p size=%llu status=%d\n",(void*)rp,(unsigned long long)rs2, rp?(int32_t)get32(rp,0):-999);
 sleep(3);
 // cancel: token only
 uint8_t* d3=calloc(1,256); size_t p3=0;
 memcpy(d3+p3,btok,bl); p3+=(bl+3)&~3ULL;
 rp=txn(handle,6,d3,p3,NULL,0,0,&rs2,&rt2);
 printf("cancel reply=%p size=%llu status=%d\n",(void*)rp,(unsigned long long)rs2, rp?(int32_t)get32(rp,0):-999);
 return 0;
}
static int do_preauth(const char* fqname){
 uint8_t* data=calloc(1,4096); size_t pos=0; u64 offs[16]; int noff=0; u64 bufsz=0;
 const char* tok="android.hidl.manager@1.0::IServiceManager";
 size_t tl=strlen(tok)+1; memcpy(data+pos,tok,tl); pos+=(tl+3)&~3ULL;
 append_str(data,&pos,fqname,offs,&noff,&bufsz);
 append_str(data,&pos,"default",offs,&noff,&bufsz);
 u64 rsize=0; struct btd rtr;
 uint8_t* rep=txn(0,1,data,pos,offs,noff,bufsz,&rsize,&rtr);
 if(!rep || rsize<12){ printf("preauth: get failed\n"); return 1; }
 u32 handle=(u32)get64(rep,12);
 printf("handle=%u\n",handle);
 const char* btok="android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint";
 // setActiveGroup(0, "/data/vendor/fingerprint/gid_0") first, like framework
 {
   uint8_t* d3=calloc(1,1024); size_t p3=0; u64 offs3[16]; int noff3=0; u64 bufsz3=0;
   size_t bl2=strlen(btok)+1; memcpy(d3+p3,btok,bl2); p3+=(bl2+3)&~3ULL;
   put32(d3,p3,0); p3+=4;
   append_str(d3,&p3,"/data/vendor/fingerprint/gid_0",offs3,&noff3,&bufsz3);
   u64 rs3=0; struct btd rt3;
   uint8_t* rp3=txn(handle,9,d3,p3,offs3,noff3,bufsz3,&rs3,&rt3);
   printf("setActiveGroup reply size=%llu status=%d rc=%d\n",(unsigned long long)rs3, rp3?(int32_t)get32(rp3,0):-999, (rp3&&rs3>=8)?(int32_t)get32(rp3,4):-999);
 }
 const char* names[2]={"preEnroll","getAuthenticatorId"};
 u32 codes[2]={2,5};
 for(int i=0;i<2;i++){
   uint8_t* d2=calloc(1,256); size_t p2=0;
   size_t bl=strlen(btok)+1; memcpy(d2+p2,btok,bl); p2+=(bl+3)&~3ULL;
   u64 rs2=0; struct btd rt2;
   uint8_t* rp=txn(handle,codes[i],d2,p2,NULL,0,0,&rs2,&rt2);
   printf("%s reply=%p size=%llu status=%d val=%llx\n",names[i],(void*)rp,(unsigned long long)rs2,
          rp?(int32_t)get32(rp,0):-999, (rp&&rs2>=12)?(unsigned long long)get64(rp,4):0ULL);
   free(d2);
 }
 return 0;
}
static int do_enum(const char* fqname){
 uint8_t* data=calloc(1,4096); size_t pos=0; u64 offs[16]; int noff=0; u64 bufsz=0;
 const char* tok="android.hidl.manager@1.0::IServiceManager";
 size_t tl=strlen(tok)+1; memcpy(data+pos,tok,tl); pos+=(tl+3)&~3ULL;
 append_str(data,&pos,fqname,offs,&noff,&bufsz);
 append_str(data,&pos,"default",offs,&noff,&bufsz);
 u64 rsize=0; struct btd rtr;
 uint8_t* rep=txn(0,1,data,pos,offs,noff,bufsz,&rsize,&rtr);
 if(!rep || rsize<12){ printf("enum: get failed\n"); return 1; }
 u32 handle=(u32)get64(rep,12);
 const char* btok="android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint";
 uint8_t* d2=calloc(1,256); size_t p2=0;
 size_t bl=strlen(btok)+1; memcpy(d2+p2,btok,bl); p2+=(bl+3)&~3ULL;
 u64 rs2=0; struct btd rt2;
 uint8_t* rp=txn(handle,7,d2,p2,NULL,0,0,&rs2,&rt2);
 printf("enumerate reply=%p size=%llu status=%d rc=%d\n",(void*)rp,(unsigned long long)rs2, rp?(int32_t)get32(rp,0):-999, (rp&&rs2>=8)?(int32_t)get32(rp,4):-999);
 sleep(2);
 return 0;
}
int main(int argc,char**argv){
 fd=open("/dev/hwbinder",O_RDWR|O_CLOEXEC);
 mmabase=mmap(NULL,1<<20,PROT_READ,MAP_SHARED,fd,0);
 if(mmabase==(uint8_t*)-1) mmabase=NULL;
 rb=malloc(1<<20); wb=malloc(1<<20);
 uint32_t cmds[2]={0x40046305U,0}; memcpy(wb,cmds,sizeof(cmds));
 struct bwr b={0}; b.read_size=1<<20; b.read_buffer=(u64)rb; b.write_size=sizeof(cmds); b.write_buffer=(u64)wb; wr(&b);
 if(argc>1 && strcmp(argv[1],"dump")==0) return do_dump();
 if(argc>1 && strcmp(argv[1],"list")==0) return do_list();
 if(argc>1 && strcmp(argv[1],"auth")==0) return do_auth(argc>2?argv[2]:"android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint");
 if(argc>1 && strcmp(argv[1],"preauth")==0) return do_preauth(argc>2?argv[2]:"android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint");
 if(argc>1 && strcmp(argv[1],"enum")==0) return do_enum(argc>2?argv[2]:"android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint");
 if(argc>1 && strcmp(argv[1],"transport")==0 && argc>2) return do_transport(argv[2], argc>3?argv[3]:NULL);
 const char* fqname = argc>1? argv[1] : "android.hardware.biometrics.fingerprint@2.1::IBiometricsFingerprint";
 const char* inst = argc>2? argv[2] : "default";
 int add_lazy_bool = argc>3 && argv[3][0]=='1';
 uint8_t* data=calloc(1,4096); size_t pos=0; u64 offs[16]; int noff=0; u64 bufsz=0;
 const char* tok = (argc>4 && argv[4][0]=='2') ? "android.hidl.manager@1.2::IServiceManager" : "android.hidl.manager@1.0::IServiceManager";
 size_t tl=strlen(tok)+1; memcpy(data+pos,tok,tl); pos+=(tl+3)&~3ULL;
 append_str(data,&pos,fqname,offs,&noff,&bufsz);
 append_str(data,&pos,inst,offs,&noff,&bufsz);
 if(add_lazy_bool){ put32(data,pos,1); pos+=4; }
 u64 rsize=0; struct btd rtr;
 uint8_t* rep=txn(0,1,data,pos,offs,noff,bufsz,&rsize,&rtr);
 if(!rep){ printf("get: no reply\n"); return 1; }
 dumphex("get reply",rep,rsize);
 if(rsize>=4){
   int32_t exc=(int32_t)get32(rep,0); printf(" status=%d\n",exc);
   u32 ty=get32(rep,4); u64 v=get64(rep,12);
   printf(" flat type=%08x val=%llu\n",ty,(unsigned long long)v);
   if(ty==0x73682a85U){
     u32 handle=(u32)v;
     const char* codes[]={"getDebugInfo","interfaceChain","getHashChain"};
     u32 cc[]={0x0f524546U,0x0f43484eU,0x0f485348U};
     for(int i=0;i<3;i++){
       uint8_t* d2=calloc(1,256); size_t p2=0;
       size_t bl=strlen("android.hidl.base@1.0::IBase")+1; memcpy(d2+p2,"android.hidl.base@1.0::IBase",bl); p2+=(bl+3)&~3ULL;
       u64 rs2=0; struct btd rt2;
       uint8_t* rp=txn(handle,cc[i],d2,p2,NULL,0,0,&rs2,&rt2);
       printf("%s reply=%p size=%llu\n",codes[i],(void*)rp,(unsigned long long)rs2);
       if(rp) dumphex(codes[i],rp,rs2);
       if(i==0 && rp && rs2>=12){
         u64 bp=get64(rp,12);
         printf("  debugInfo contents @%llx: ",(unsigned long long)bp);
         uint8_t* dbp=(uint8_t*)(uintptr_t)bp;
         for(int k=0;k<24;k++) printf("%02x",dbp[k]);
         printf("\n  pid=%u sharedFd=%u arch=%u\n",get32(dbp,0),get32(dbp,4),get32(dbp,8));
         fflush(stdout);
       }
       free(d2);
     }
   }
 }
 return 0;
}
