/* For musl's code here: Rustux's text is UTF-8 in every locale */
#ifndef _RX_LOCALE_IMPL_H
#define _RX_LOCALE_IMPL_H
#include <stdlib.h>
#include "features.h"
#define CURRENT_UTF8 1
#undef MB_CUR_MAX
#define MB_CUR_MAX 4
#endif
