#include <jack/jack.h>
#include <array>
#include <atomic>
#include <csignal>
#include <cstdio>
#include <cstring>
#include <sstream>
#include <string>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/stat.h>
#include <unistd.h>
#include <poll.h>
#include "dsp.hpp"
static_assert(std::atomic<float>::is_always_lock_free);
static_assert(std::atomic<unsigned>::is_always_lock_free);
std::array<jack_port_t*,8> in{},out{};
std::array<std::atomic<float>,8> gains{}, volumes{}, input_peaks{}, peaks{};
std::array<float,8> levels{};
std::array<std::atomic<unsigned>,8> sources{};
std::array<unsigned,8> previous_sources{};
std::array<std::atomic<bool>,8> mutes{};
std::atomic<unsigned> solo_mask{0};
std::atomic<unsigned> xruns{0};
volatile std::sig_atomic_t running=1;
void stop(int){running=0;}
int xrun(void*){++xruns;return 0;}
void shutdown(void*){running=0;}
int process(jack_nframes_t n,void*){
 const unsigned solo = solo_mask.load(std::memory_order_relaxed);
 std::array<const float*,8> inputs{};
 for(unsigned c=0;c<8;c++){
  inputs[c]=static_cast<const float*>(jack_port_get_buffer(in[c],n));
  float input_peak=0.f;
  for(unsigned i=0;i<n;i++){
   const float sample=inputs[c][i];
   if(std::isfinite(sample)) input_peak=std::fmax(input_peak,std::fabs(sample));
  }
  input_peaks[c].store(input_peak,std::memory_order_relaxed);
 }
 for(unsigned c=0;c<8;c++){
 auto* b=static_cast<float*>(jack_port_get_buffer(out[c],n));
 const unsigned source=sources[c].load(std::memory_order_relaxed);
 const float* a=source ? inputs[source-1] : nullptr;
 const bool silent=!a || channel_is_silent(mutes[c].load(std::memory_order_relaxed),solo,c);
 const float target=silent ? 0.f : gains[source-1].load(std::memory_order_relaxed)*volumes[c].load(std::memory_order_relaxed);
 float level=source==previous_sources[c] ? levels[c] : 0.f;
 float output_peak=0;
 const float step=n ? (target-level)/n : 0.f;
 for(unsigned i=0;i<n;i++){
 level+=step;
 b[i]=a ? process_sample(a[i],level,false) : 0.f;
 output_peak=std::fmax(output_peak,std::fabs(b[i]));
 }
 levels[c]=target;
 previous_sources[c]=source;
 peaks[c].store(output_peak,std::memory_order_relaxed);
 }return 0;
}
std::string command(const std::string& line,jack_client_t* client){
 std::istringstream s(line);std::string op,extra;int c;float v;s>>op;
 if(op=="status" && !(s>>extra)){
 std::ostringstream o;o<<"{\"sampleRate\":"<<jack_get_sample_rate(client)<<",\"bufferSize\":"<<jack_get_buffer_size(client)<<",\"xruns\":"<<xruns.load()<<",\"channels\":[";
 const unsigned solo = solo_mask.load(std::memory_order_relaxed);
 for(int i=0;i<8;i++){if(i)o<<',';o<<"{\"id\":"<<i+1<<",\"gain\":"<<gains[i].load()<<",\"volume\":"<<volumes[i].load()<<",\"mute\":"<<(mutes[i].load()?"true":"false")<<",\"solo\":"<<((solo & (1u << i))?"true":"false")<<",\"source\":"<<sources[i].load()<<",\"inputPeak\":"<<input_peaks[i].load()<<",\"peak\":"<<peaks[i].load()<<'}';}o<<"]}";return o.str();}
 if(op=="source"){
  int source;
  if(!(s>>c>>source) || (s>>extra) || c<1 || c>8 || source<0 || source>8)
   return "{\"ok\":false}";
  if(!mutes[c-1].load()) return "{\"ok\":false,\"reason\":\"output_active\"}";
  sources[c-1].store(static_cast<unsigned>(source));
  return "{\"ok\":true}";
 }
 if((op=="gain"||op=="volume"||op=="mute"||op=="solo") && (s>>c>>v) && !(s>>extra) && c>=1&&c<=8&&std::isfinite(v)){
 if(op=="gain"&&v>=0&&v<=2){gains[c-1]=v;return "{\"ok\":true}";}
 if(op=="volume"&&v>=0&&v<=1){volumes[c-1]=v;return "{\"ok\":true}";}
 if(op=="mute"&&(v==0||v==1)){mutes[c-1]=(v==1);return "{\"ok\":true}";}
 if(op=="solo"&&(v==0||v==1)){
 const unsigned bit=1u << (c-1);
 const unsigned solo=solo_mask.load(std::memory_order_relaxed);
 solo_mask.store(v==1 ? solo | bit : solo & ~bit,std::memory_order_relaxed);
 return "{\"ok\":true}";
 }}
 return "{\"ok\":false}";
}
int main(int argc,char**argv){
 if(argc!=2||strlen(argv[1])>=sizeof(sockaddr_un::sun_path))return 2;
 signal(SIGINT,stop);signal(SIGTERM,stop);signal(SIGPIPE,SIG_IGN);
 auto* client=jack_client_open("klangkern",JackNoStartServer,nullptr);if(!client){fprintf(stderr,"JACK unavailable\n");return 1;}
 for(int i=0;i<8;i++){gains[i]=1;volumes[i]=1;mutes[i]=true;sources[i]=i+1;in[i]=jack_port_register(client,("in_"+std::to_string(i+1)).c_str(),JACK_DEFAULT_AUDIO_TYPE,JackPortIsInput,0);out[i]=jack_port_register(client,("out_"+std::to_string(i+1)).c_str(),JACK_DEFAULT_AUDIO_TYPE,JackPortIsOutput,0);if(!in[i]||!out[i])return 1;}
 jack_set_process_callback(client,process,nullptr);jack_set_xrun_callback(client,xrun,nullptr);jack_on_shutdown(client,shutdown,nullptr);if(jack_activate(client))return 1;
 int fd=socket(AF_UNIX,SOCK_STREAM,0);sockaddr_un addr{};addr.sun_family=AF_UNIX;strcpy(addr.sun_path,argv[1]);umask(0077);unlink(argv[1]);if(fd<0||bind(fd,(sockaddr*)&addr,sizeof(addr))||listen(fd,8)){perror("socket");return 1;}
 while(running){pollfd p{fd,POLLIN,0};if(poll(&p,1,200)<=0)continue;int peer=accept(fd,nullptr,nullptr);if(peer<0)continue;timeval tv{1,0};setsockopt(peer,SOL_SOCKET,SO_RCVTIMEO,&tv,sizeof(tv));setsockopt(peer,SOL_SOCKET,SO_SNDTIMEO,&tv,sizeof(tv));std::string line;char ch;while(line.size()<128&&read(peer,&ch,1)==1&&ch!='\n')line+=ch;auto response=command(line,client)+"\n";send(peer,response.data(),response.size(),MSG_NOSIGNAL);close(peer);}
 close(fd);unlink(argv[1]);jack_client_close(client);
}
