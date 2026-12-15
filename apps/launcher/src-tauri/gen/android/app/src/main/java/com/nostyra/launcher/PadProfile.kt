package com.nostyra.launcher

internal enum class PadKind { SNES, PS1 }

internal data class PadProfile(val kind: PadKind, val label: String?, val accent: Int, val displayAspect: Float?)

internal fun padProfile(corePath: String?, systemLabel: String?): PadProfile {
    val playStation = corePath?.endsWith("/libnostyra_pcsx-rearmed.so") == true
    val snes = corePath?.endsWith("/libnostyra_supafaust.so") == true
    return PadProfile(
        if (playStation) PadKind.PS1 else PadKind.SNES,
        systemLabel?.takeIf { it.isNotBlank() },
        if (playStation) 0xff5fb4ff.toInt() else 0xff8b7cf6.toInt(),
        if (playStation || snes) 4f / 3f else null,
    )
}
