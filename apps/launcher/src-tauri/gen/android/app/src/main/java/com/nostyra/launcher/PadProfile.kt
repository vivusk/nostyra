package com.nostyra.launcher

internal enum class PadKind {
    SNES, PS1, DS, N64, DREAMCAST, PSP, GAMECUBE;

    /** One large stick. All sticks of these pads are always on. */
    val hasLargeStick get() = this == N64 || this == DREAMCAST || this == PSP || this == GAMECUBE

    /** Symbols on the face buttons and a D-pad of four parts. */
    val looksLikePlayStation get() = this == PS1 || this == PSP
}

internal data class PadProfile(val kind: PadKind, val label: String?, val accent: Int, val displayAspect: Float?)

private val SNES_CORES = listOf("snes9x", "nostyra_snes")
private val PS1_CORES = listOf("pcsx-rearmed", "nostyra_psx")
private val DS_CORES = listOf("nostyra_nds")
private val N64_CORES = listOf("nostyra_n64")
private val DREAMCAST_CORES = listOf("nostyra_dreamcast")
private val PSP_CORES = listOf("nostyra_psp")
private val GAMECUBE_CORES = listOf("nostyra_gamecube")

internal fun padProfile(corePath: String?, systemLabel: String?): PadProfile {
    fun isOneOf(cores: List<String>) = cores.any { corePath?.endsWith("/libnostyra_$it.so") == true }
    val kind = when {
        isOneOf(PS1_CORES) -> PadKind.PS1
        isOneOf(DS_CORES) -> PadKind.DS
        isOneOf(N64_CORES) -> PadKind.N64
        isOneOf(DREAMCAST_CORES) -> PadKind.DREAMCAST
        isOneOf(PSP_CORES) -> PadKind.PSP
        isOneOf(GAMECUBE_CORES) -> PadKind.GAMECUBE
        else -> PadKind.SNES
    }
    val accent = if (kind.looksLikePlayStation) 0xff5fb4ff else 0xff8b7cf6
    // The PSP has a wide screen of its own.
    val onTelevision = kind in listOf(PadKind.PS1, PadKind.N64, PadKind.DREAMCAST, PadKind.GAMECUBE) || isOneOf(SNES_CORES)
    return PadProfile(
        kind,
        systemLabel?.takeIf { it.isNotBlank() },
        accent.toInt(),
        if (onTelevision) 4f / 3f else null,
    )
}
