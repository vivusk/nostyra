#pragma once
#include "hardware.h"

void work_begin(void);
/* A few lines' time of what games do besides drawing; `step` says what. */
void work(u32 step);
