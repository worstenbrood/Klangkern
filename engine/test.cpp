#include "dsp.hpp"
#include <cassert>
int main(){assert(process_sample(.5f,2,false)==1);assert(process_sample(-.5f,.5f,false)==-.25f);assert(process_sample(1,2,true)==0);assert(process_sample(0,1,false)==0);}
