package com.nostyra.launcher

internal enum class PadKind {
    SNES,
    /** NES, Game Boy and Game Boy Color. */
    TWO_BUTTONS,
    GBA, MEGA_DRIVE,
    /** Master System and SG-1000. */
    MASTER_SYSTEM,
    GAME_GEAR,
    ATARI_2600, ATARI_7800, LYNX, PS1, PS2, DS, N64, DREAMCAST, PSP, GAMECUBE,
    /** The Remote with a Nunchuk, alone, and held sideways; see [WiiGrip]. */
    WII, WII_REMOTE, WII_SIDEWAYS;

    /** In a low window the pad shrinks until it fits under the picture. */
    val fitsLowWindows get() = this == N64 || this == DREAMCAST || this == PSP || this == GAMECUBE || isWii

    val isWii get() = this == WII || this == WII_REMOTE || this == WII_SIDEWAYS

    /** Symbols on the face buttons and a D-pad of four parts. */
    val looksLikePlayStation get() = this == PS1 || this == PS2 || this == PSP
}

internal const val ACCENT = 0xff8b7cf6.toInt()
private const val PLAYSTATION_ACCENT = 0xff5fb4ff.toInt()

/** [grip]: only for a Wii game. */
internal data class PadProfile(
    val kind: PadKind, val label: String?, val accent: Int, val displayAspect: Float?, val grip: WiiGrip? = null,
)

/** The shape of the picture while no game shows one. */
internal val PadProfile.usualAspect: Float
    get() = displayAspect ?: when (kind) {
        PadKind.GBA -> 3f / 2f
        PadKind.GAME_GEAR -> 10f / 9f
        PadKind.LYNX -> 160f / 102f
        PadKind.PSP -> 480f / 272f
        PadKind.TWO_BUTTONS -> if (label == "NES") GAME_ASPECT else 10f / 9f
        else -> GAME_ASPECT
    }

private val SNES_CORES = listOf("snes9x", "nostyra_snes")
private val PS1_CORES = listOf("pcsx-rearmed", "nostyra_psx")
private val PS2_CORES = listOf("nostyra_ps2")
private val DS_CORES = listOf("nostyra_nds")
private val N64_CORES = listOf("nostyra_n64")
private val DREAMCAST_CORES = listOf("nostyra_dreamcast")
private val PSP_CORES = listOf("nostyra_psp")
private val GAMECUBE_CORES = listOf("nostyra_gamecube")
/** GameCube and Wii have one core. This is `WII.short_label` in crates/system-catalog. */
private const val WII_LABEL = "Wii"
/** By `short_label` in crates/system-catalog, as the choice of a core changes no buttons. Their
 *  buttons are `pad_actions` there. */
private val SIMPLE_PADS = mapOf(
    "NES" to PadKind.TWO_BUTTONS, "GB" to PadKind.TWO_BUTTONS, "GBC" to PadKind.TWO_BUTTONS,
    "GBA" to PadKind.GBA, "MD" to PadKind.MEGA_DRIVE, "SMS" to PadKind.MASTER_SYSTEM,
    "GG" to PadKind.GAME_GEAR, "SG" to PadKind.MASTER_SYSTEM,
    "2600" to PadKind.ATARI_2600, "7800" to PadKind.ATARI_7800, "Lynx" to PadKind.LYNX,
)

/** [grip]: what the player chose, in case it is a Wii game. */
internal fun padProfile(corePath: String?, systemLabel: String?, grip: WiiGrip = WiiGrip.NUNCHUK): PadProfile {
    fun isOneOf(cores: List<String>) = cores.any { corePath?.endsWith("/libnostyra_$it.so") == true }
    val wii = isOneOf(GAMECUBE_CORES) && systemLabel == WII_LABEL
    val kind = when {
        isOneOf(PS1_CORES) -> PadKind.PS1
        isOneOf(PS2_CORES) -> PadKind.PS2
        isOneOf(DS_CORES) -> PadKind.DS
        isOneOf(N64_CORES) -> PadKind.N64
        isOneOf(DREAMCAST_CORES) -> PadKind.DREAMCAST
        isOneOf(PSP_CORES) -> PadKind.PSP
        wii -> grip.kind
        isOneOf(GAMECUBE_CORES) -> PadKind.GAMECUBE
        else -> SIMPLE_PADS[systemLabel] ?: PadKind.SNES
    }
    val accent = if (kind.looksLikePlayStation) PLAYSTATION_ACCENT else ACCENT
    // The PSP has a wide screen of its own.
    val onTelevision = isOneOf(SNES_CORES) ||
        kind in listOf(PadKind.PS1, PadKind.PS2, PadKind.N64, PadKind.DREAMCAST, PadKind.GAMECUBE)
    return PadProfile(
        kind,
        systemLabel?.takeIf { it.isNotBlank() },
        accent,
        if (wii) 16f / 9f else if (onTelevision) 4f / 3f else null,
        grip.takeIf { wii },
    )
}
