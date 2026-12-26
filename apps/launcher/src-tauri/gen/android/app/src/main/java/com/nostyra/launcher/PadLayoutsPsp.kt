package com.nostyra.launcher

/** PSP: as the Dreamcast, with the plain shoulder buttons L and R, and with Select. */
internal fun pspLayout(below: Boolean) = stickAndFaceButtons(below, PadControl.L, PadControl.R, select = true)
