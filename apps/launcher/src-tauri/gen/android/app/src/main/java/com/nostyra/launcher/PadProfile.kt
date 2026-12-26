package com.nostyra.launcher

internal enum class PadKind {
    SNES, PS1, DS, N64, DREAMCAST;

    /** One large stick that is always on. */
    val hasOneStick get() = this == N64 || this == DREAMCAST
}

internal data class PadProfile(val kind: PadKind, val label: String?, val accent: Int, val displayAspect: Float?)

private val SNES_CORES = listOf("snes9x", "nostyra_snes")
private val PS1_CORES = listOf("pcsx-rearmed", "nostyra_psx")
private val DS_CORES = listOf("nostyra_nds")
private val N64_CORES = listOf("nostyra_n64")
private val DREAMCAST_CORES = listOf("nostyra_dreamcast")

internal fun padProfile(corePath: String?, systemLabel: String?): PadProfile {
    fun isOneOf(cores: List<String>) = cores.any { corePath?.endsWith("/libnostyra_$it.so") == true }
    val kind = when {
        isOneOf(PS1_CORES) -> PadKind.PS1
        isOneOf(DS_CORES) -> PadKind.DS
        isOneOf(N64_CORES) -> PadKind.N64
        isOneOf(DREAMCAST_CORES) -> PadKind.DREAMCAST
        else -> PadKind.SNES
    }
    val accent = if (kind == PadKind.PS1) 0xff5fb4ff else 0xff8b7cf6
    val onTelevision = kind == PadKind.PS1 || kind.hasOneStick || isOneOf(SNES_CORES)
    return PadProfile(
        kind,
        systemLabel?.takeIf { it.isNotBlank() },
        accent.toInt(),
        if (onTelevision) 4f / 3f else null,
    )
}
