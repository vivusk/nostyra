package com.nostyra.launcher

internal enum class PadKind { SNES, PS1 }

internal data class PadProfile(val kind: PadKind, val label: String?, val accent: Int, val displayAspect: Float?)

private val SNES_CORES = listOf("snes9x", "nostyra_snes")
private val PS1_CORES = listOf("pcsx-rearmed", "nostyra_psx")

internal fun padProfile(corePath: String?, systemLabel: String?): PadProfile {
    fun isOneOf(cores: List<String>) = cores.any { corePath?.endsWith("/libnostyra_$it.so") == true }
    val playStation = isOneOf(PS1_CORES)
    val snes = isOneOf(SNES_CORES)
    return PadProfile(
        if (playStation) PadKind.PS1 else PadKind.SNES,
        systemLabel?.takeIf { it.isNotBlank() },
        if (playStation) 0xff5fb4ff.toInt() else 0xff8b7cf6.toInt(),
        if (playStation || snes) 4f / 3f else null,
    )
}
