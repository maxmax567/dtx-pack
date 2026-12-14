/*
 * AURORA - prototipo de compresor de texto sin pérdida (context mixing)
 *
 * Arquitectura (bit a bit, predicción -> codificador aritmético de 32 bits):
 *   1. 13 modelos de contexto (orden 0-8, palabra, dispersos, byte esperado
 *      por el match model). Cada slot guarda DOS estimadores:
 *        - p: tasa adaptativa 1/n (estadística estacionaria)
 *        - q: tasa rápida fija     (no estacionaria)
 *      y un checksum para detectar colisiones.
 *   2. 2 match models (min 5 y 11 bytes) con confianza aprendida por longitud.
 *   3. Red de mezcla de 2 capas: 3 mezcladores con selectores distintos
 *      (bits parciales / estado de match / byte previo) + mezclador final.
 *   4. 2 etapas APM/SSE con interpolación.
 *   5. El compresor prueba 3 presets de hiperparámetros y guarda el mejor
 *      en la cabecera (el descompresor solo lee el preset).
 *
 * Uso: aurora c in out | aurora d in out
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <math.h>

typedef uint8_t u8; typedef uint16_t u16; typedef uint32_t u32; typedef uint64_t u64;

#define NCTX 13
#define NMM 2
#define NIN (NCTX*2 + NMM*2 + 1)
#define NPRESET 3

static const int MINL[NMM] = {5, 11};
static const int TB[NCTX] = {16,20,22,22,22,22,22,22,22,22,22,22,22};
static const float P_LR[NPRESET]  = {0.0025f, 0.0060f, 0.0120f};
static const int   P_LIM[NPRESET] = {255, 80, 30};

static float ST[4096];
static int RT[256];

typedef struct { u16 p, q; u8 n, chk; } Slot;

typedef struct {
    float lr; int lim;
    u8 *buf; u32 pos;
    u32 c0, c4, c8; int bp;
    u32 w0, w1;
    Slot *T[NCTX]; u32 h[NCTX]; Slot *cur[NCTX];
    u32 *ht[NMM]; u32 ptr[NMM], len[NMM]; float mp[NMM][32]; int mpred[NMM], mpi[NMM];
    float in[NIN];
    float *W[3]; int sel[3]; float dot[3], pr[3], x[3];
    float *WF; float pf, dotf;
    float *A1, *A2; int a1i, a2i; float a1w, a2w, pa1, pa2;
    float pfinal;
} P;

static inline float sq(float x){ if(x>20)x=20; if(x<-20)x=-20; return 1.0f/(1.0f+expf(-x)); }
static inline float stf(float p){ if(p<0.001f)p=0.001f; if(p>0.999f)p=0.999f; return logf(p/(1-p)); }
static inline float clampf(float x,float a){ return x>a?a:(x<-a?-a:x); }
static inline u32 hh(u32 a,u32 b){ u32 x=a*0x9E3779B1u ^ ((b+0x7F4A7C15u)*0x85EBCA6Bu); x^=x>>15; x*=0x2C1B3C6Du; x^=x>>13; return x; }

static void init_tables(void){
    for(int i=0;i<4096;i++) ST[i]=logf((i+0.5f)/(4096-i-0.5f));
    for(int n=0;n<256;n++) RT[n]=(int)(65536.0/(n+1.5));
}

static P* p_new(int preset, u32 total){
    P*s=calloc(1,sizeof(P));
    s->lr=P_LR[preset]; s->lim=P_LIM[preset];
    s->buf=malloc(total+8);
    for(int i=0;i<NCTX;i++){
        size_t n=(size_t)1<<TB[i];
        s->T[i]=malloc(n*sizeof(Slot));
        for(size_t j=0;j<n;j++){ s->T[i][j].p=32768; s->T[i][j].q=32768; s->T[i][j].n=0; s->T[i][j].chk=0; }
    }
    for(int k=0;k<NMM;k++){ s->ht[k]=calloc(1<<20,4); for(int j=0;j<32;j++) s->mp[k][j]=0.6f+0.01f*j; }
    int ns[3]={256,128,256};
    for(int k=0;k<3;k++){ s->W[k]=malloc(sizeof(float)*ns[k]*NIN); for(int j=0;j<ns[k]*NIN;j++) s->W[k][j]=0.12f; }
    s->WF=malloc(sizeof(float)*256*3); for(int j=0;j<256*3;j++) s->WF[j]=1.0f/3;
    s->A1=malloc(sizeof(float)*65536*33); s->A2=malloc(sizeof(float)*65536*33);
    for(int c=0;c<65536;c++) for(int j=0;j<33;j++){ float v=sq((j-16)/2.0f); s->A1[c*33+j]=v; s->A2[c*33+j]=v; }
    s->c0=1;
    return s;
}
static void p_free(P*s){
    for(int i=0;i<NCTX;i++) free(s->T[i]);
    for(int k=0;k<NMM;k++) free(s->ht[k]);
    for(int k=0;k<3;k++) free(s->W[k]);
    free(s->WF); free(s->A1); free(s->A2); free(s->buf); free(s);
}

static inline float apm_get(float *t,int ctx,float st,int *idx,float *w){
    float pos=(clampf(st,7.99f)+8.0f)*2.0f; int lo=(int)pos; float f=pos-lo;
    *idx=ctx*33+lo; *w=f;
    return t[*idx]*(1-f)+t[*idx+1]*f;
}
static inline void apm_upd(float *t,int idx,float w,int bit,float rate){
    t[idx]  += (bit-t[idx])*rate*(1-w);
    t[idx+1]+= (bit-t[idx+1])*rate*w;
}

/* devuelve P(bit=1) en 16 bits */
static int predict(P*s){
    float *in=s->in; u32 c0=s->c0; int bp=s->bp;
    for(int i=0;i<NCTX;i++){
        u32 x=(s->h[i]^(c0*0x9E3779B1u))*0x85EBCA6Bu; x^=x>>13; x*=0xC2B2AE35u; x^=x>>16;
        Slot*sl=&s->T[i][x>>(32-TB[i])]; u8 chk=(u8)(x&255);
        if(sl->chk!=chk){ sl->p=32768; sl->q=32768; sl->n=0; sl->chk=chk; }
        s->cur[i]=sl;
        in[2*i]=ST[sl->p>>4]; in[2*i+1]=ST[sl->q>>4];
    }
    for(int k=0;k<NMM;k++){
        float a=0,b=0; s->mpred[k]=-1;
        if(s->len[k]>0){
            u32 pb=s->buf[s->ptr[k]];
            if(((pb|256)>>(8-bp))==c0){
                int bit=(pb>>(7-bp))&1; u32 l=s->len[k]; int lb=l>31?31:(int)l;
                float st=stf(s->mp[k][lb]); float conf=(l>32?32:l)/16.0f;
                a=bit?st:-st; b=bit?conf:-conf; s->mpred[k]=bit; s->mpi[k]=lb;
            }
        }
        in[2*NCTX+2*k]=a; in[2*NCTX+2*k+1]=b;
    }
    in[NIN-1]=0.3f;
    /* selectores */
    int mb0=0; if(s->mpred[0]>=0){ u32 l=s->len[0]; mb0=1+(l>=32?3:(l>=16?2:(l>=8?1:0))); }
    s->sel[0]=c0; s->sel[1]=(mb0*2+(s->mpred[1]>=0))*8+bp; s->sel[2]=s->c4&255;
    for(int k=0;k<3;k++){
        float *w=s->W[k]+s->sel[k]*NIN, d=0;
        for(int j=0;j<NIN;j++) d+=w[j]*in[j];
        s->dot[k]=d; s->pr[k]=sq(d); s->x[k]=clampf(d,12.0f);
    }
    float *wf=s->WF+c0*3; float df=0;
    for(int k=0;k<3;k++) df+=wf[k]*s->x[k];
    s->dotf=df; s->pf=sq(df);
    int c1=s->c4&255, c2=(s->c4>>8)&255;
    s->pa1=apm_get(s->A1,c0|(c1<<8),df,&s->a1i,&s->a1w);
    s->pa2=apm_get(s->A2,(hh(c0|(c1<<8),c2)&0xFFFF),df,&s->a2i,&s->a2w);
    float p=0.5f*s->pf+0.25f*s->pa1+0.25f*s->pa2;
    int p16=(int)(p*65536.0f); if(p16<24)p16=24; if(p16>65536-24)p16=65536-24;
    return p16;
}

static void byte_update(P*s){
    u32 c=s->c0&255;
    s->buf[s->pos++]=(u8)c;
    s->c8=(s->c8<<8)|(s->c4>>24); s->c4=(s->c4<<8)|c; s->c0=1; s->bp=0;
    u32 lc=(c>='A'&&c<='Z')?c+32:c;
    if((lc>='a'&&lc<='z')||c>=128) s->w0=(s->w0+lc+1)*0x2F0B4C27u;
    else if(s->w0){ s->w1=s->w0; s->w0=0; }
    /* match models */
    for(int k=0;k<NMM;k++){
        if(s->len[k]>0 && s->buf[s->ptr[k]]==c){ if(s->len[k]<65535) s->len[k]++; s->ptr[k]++; } else s->len[k]=0;
        if(s->pos>=(u32)MINL[k]){
            u32 hv=0; for(int j=1;j<=MINL[k];j++) hv=(hv+s->buf[s->pos-j]+1)*0x3D4D51CBu;
            hv>>=12;
            if(s->len[k]==0){
                u32 cand=s->ht[k][hv];
                if(cand>0){
                    u32 l=0; while(l<48 && l<cand && s->buf[cand-1-l]==s->buf[s->pos-1-l]) l++;
                    if(l>=(u32)MINL[k]){ s->len[k]=l; s->ptr[k]=cand; }
                }
            }
            s->ht[k][hv]=s->pos;
        }
    }
    u32 c4=s->c4,c8=s->c8,b[NCTX];
    b[0]=0; b[1]=c4&255; b[2]=c4&0xFFFF; b[3]=c4&0xFFFFFF; b[4]=c4;
    b[5]=hh(c4,c8&0xFF); b[6]=hh(c4,c8&0xFFFF); b[7]=hh(c4,c8);
    b[8]=s->w0; b[9]=hh(s->w0,s->w1);
    b[10]=(c4>>8)&0xFFFF; b[11]=(c4&0xFF)|(((c4>>16)&0xFF)<<8);
    b[12]=s->len[0]>0 ? (u32)(s->buf[s->ptr[0]]+1)|((s->len[0]>15?15:s->len[0])<<9) : 0;
    for(int i=0;i<NCTX;i++) s->h[i]=hh(b[i],i+1);
}

static void update(P*s,int bit){
    float lr=s->lr*(1.0f+10.0f/(1.0f+s->pos/1024.0f));
    float ef=bit-s->pf; float *wf=s->WF+s->c0*3;
    for(int k=0;k<3;k++) wf[k]+=0.002f*ef*s->x[k];
    for(int k=0;k<3;k++){
        float e=(bit-s->pr[k])*lr; float *w=s->W[k]+s->sel[k]*NIN;
        for(int j=0;j<NIN;j++) w[j]+=e*s->in[j];
    }
    apm_upd(s->A1,s->a1i,s->a1w,bit,0.02f);
    apm_upd(s->A2,s->a2i,s->a2w,bit,0.02f);
    int tgt=bit?65535:0;
    for(int i=0;i<NCTX;i++){
        Slot*sl=s->cur[i];
        sl->p+=(int)(((int64_t)(tgt-sl->p)*RT[sl->n])>>16);
        sl->q+=(tgt-sl->q)>>3;
        if(sl->n<s->lim) sl->n++;
    }
    for(int k=0;k<NMM;k++) if(s->mpred[k]>=0){
        float *m=&s->mp[k][s->mpi[k]]; *m+=((bit==s->mpred[k])-*m)*0.02f;
    }
    s->c0=(s->c0<<1)|bit; s->bp++;
    if(s->bp==8) byte_update(s);
}

/* ---- codificador aritmético ---- */
typedef struct { u8*o; size_t n,cap; u32 x1,x2; } Enc;
static void put(Enc*e,u8 b){ if(e->n==e->cap){e->cap*=2;e->o=realloc(e->o,e->cap);} e->o[e->n++]=b; }
static void enc_bit(Enc*e,int bit,int p16){
    u32 xm=e->x1+(u32)(((u64)(e->x2-e->x1)*p16)>>16);
    if(bit) e->x2=xm; else e->x1=xm+1;
    while(((e->x1^e->x2)&0xFF000000u)==0){ put(e,e->x2>>24); e->x1<<=8; e->x2=(e->x2<<8)|255; }
}

static u8* compress_preset(const u8*in,u32 n,int preset,size_t*outn){
    init_tables();
    P*s=p_new(preset,n); byte_update(s); s->pos=0; /* inicializa contextos */
    Enc e={malloc(n/2+64),0,n/2+64,0,0xFFFFFFFFu};
    for(u32 i=0;i<n;i++) for(int j=7;j>=0;j--){
        int bit=(in[i]>>j)&1; int p=predict(s); enc_bit(&e,bit,p); update(s,bit);
    }
    put(&e,e.x1>>24); put(&e,(e.x1>>16)&255); put(&e,(e.x1>>8)&255); put(&e,e.x1&255);
    p_free(s); *outn=e.n; return e.o;
}

int main(int argc,char**argv){
    if(argc<4){ fprintf(stderr,"uso: aurora c|d entrada salida\n"); return 1; }
    FILE*f=fopen(argv[2],"rb"); if(!f){perror("in");return 1;}
    fseek(f,0,SEEK_END); long sz=ftell(f); fseek(f,0,SEEK_SET);
    u8*in=malloc(sz+1); if(fread(in,1,sz,f)!=(size_t)sz){return 1;} fclose(f);
    FILE*g=fopen(argv[3],"wb");
    if(argv[1][0]=='c'){
        size_t best=0; u8*bo=NULL; int bp=0;
        for(int p=0;p<NPRESET;p++){
            size_t n; u8*o=compress_preset(in,(u32)sz,p,&n);
            fprintf(stderr,"  preset %d -> %zu bytes\n",p,n);
            if(!bo||n<best){ free(bo); bo=o; best=n; bp=p; } else free(o);
        }
        u8 hdr[6]={0xA7,(u8)bp,(u8)sz,(u8)(sz>>8),(u8)(sz>>16),(u8)(sz>>24)};
        fwrite(hdr,1,6,g); fwrite(bo,1,best,g);
    } else {
        if(sz<10||in[0]!=0xA7){fprintf(stderr,"formato inválido\n");return 1;}
        int preset=in[1]; u32 n=in[2]|(in[3]<<8)|(in[4]<<16)|((u32)in[5]<<24);
        init_tables(); P*s=p_new(preset,n); byte_update(s); s->pos=0;
        const u8*src=in+6; long sp=0, sl=sz-6;
        u32 x1=0,x2=0xFFFFFFFFu,x=0;
        for(int i=0;i<4;i++) x=(x<<8)|(sp<sl?src[sp++]:0);
        for(u32 i=0;i<n;i++){
            for(int j=0;j<8;j++){
                int p=predict(s);
                u32 xm=x1+(u32)(((u64)(x2-x1)*p)>>16);
                int bit=x<=xm; if(bit) x2=xm; else x1=xm+1;
                while(((x1^x2)&0xFF000000u)==0){ x1<<=8; x2=(x2<<8)|255; x=(x<<8)|(sp<sl?src[sp++]:0); }
                update(s,bit);
            }
        }
        fwrite(s->buf,1,n,g); p_free(s);
    }
    fclose(g); return 0;
}
