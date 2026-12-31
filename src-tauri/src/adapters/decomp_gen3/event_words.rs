//! What each word at the start of a script line does with a map or a person.

use std::collections::BTreeSet;
use std::sync::LazyLock;

/// The game's own commands that take neither, though a number in one could look like a person.
const NEITHER: &str = "nop nop1 end return call goto goto_if call_if gotostd callstd gotostd_if
    callstd_if returnram endram setmysteryeventstatus loadword loadbyte loadpointer setptr
    loadbytefromptr setptrbyte copylocal copybyte setvar addvar subvar copyvar setorcopyvar
    compare compare_local_to_local compare_local_to_value compare_local_to_ptr
    compare_ptr_to_local compare_ptr_to_value compare_ptr_to_ptr compare_var_to_value
    compare_var_to_var callnative gotonative special specialvar waitstate delay setflag clearflag
    checkflag initclock dotimebasedevents gettime playse waitse playfanfare waitfanfare playbgm
    savebgm fadedefaultbgm fadenewbgm fadeoutbgm fadeinbgm setdynamicaifunc additem removeitem
    checkitemspace checkitem checkitemtype addpcitem checkpcitem adddecoration removedecoration
    checkdecor checkdecorspace getplayerxy getpartysize trainerbattlebegin dotrainerbattle
    checktrainerflag settrainerflag cleartrainerflag waitmessage message closemessage lock lockall
    release releaseall faceplayer waitbuttonpress yesnobox multichoice multichoicedefault
    multichoicegrid drawbox erasebox drawboxtext showmonpic hidemonpic showcontestpainting
    showcontestwinner braillemessage brailleformat givemon giveegg setmonmove checkpartymove
    checkfieldmove bufferspeciesname bufferleadmonspeciesname bufferpartymonnick bufferitemname
    bufferitemnameplural bufferdecorationname buffermovename buffernumberstring bufferstdstring
    bufferstring buffercontestname buffertrainerclassname buffertrainername bufferboxname vmessage
    pokemart pokemartdecoration pokemartdecoration2 playslotmachine setberrytree choosecontestmon
    startcontest showcontestresults contestlinktransfer random addmoney removemoney checkmoney
    showmoneybox hidemoneybox updatemoneybox getpokenewsactive fadescreen fadescreenspeed
    fadescreenswapbuffers setflashlevel animateflash messageautoscroll dofieldeffect
    setfieldeffectargument waitfieldeffect setrespawn checkplayergender playmoncry waitmoncry
    setmetatile resetweather setweather doweather setstepcallback setmaplayoutindex opendoor
    closedoor waitdooranim setdooropen setdoorclosed addelevmenuitem showelevmenu checkcoins
    addcoins removecoins showcoinsbox hidecoinsbox updatecoinsbox setwildbattle dowildbattle
    setvaddress vgoto vcall vgoto_if vcall_if vbuffermessage vbufferstring incrementgamestat
    textcolor loadhelp unloadhelp signmsg normalmsg comparehiddenvar messageinstant
    setmodernfatefulencounter checkmodernfatefulencounter setmonmetlocation createvobject
    turnvobject map_script map_script_2 msgbox giveitem finditem givedecoration switch case
    giveitem_msg register_matchcall braillemsgbox goto_if_set goto_if_unset goto_if_eq goto_if_ne
    goto_if_lt goto_if_le goto_if_gt goto_if_ge call_if_set call_if_unset call_if_eq call_if_ne
    call_if_lt call_if_le call_if_gt call_if_ge goto_if_defeated goto_if_not_defeated
    call_if_defeated call_if_not_defeated famechecker setspecialtalkscript getbraillestringwidth
    if elif while flag var defeated value format moves const default";

/// The game's own commands that move or change someone, who comes first.
const MOVERS: &[&str] = &[
    "applymovement",
    "applymovementat",
    "waitmovement",
    "waitmovementat",
    "removeobject",
    "removeobjectat",
    "addobject",
    "addobjectat",
    "setobjectxy",
    "setobjectxyperm",
    "showobject",
    "showobjectat",
    "hideobject",
    "hideobjectat",
    "turnobject",
    "setobjectmovementtype",
    "copyobjectxytoperm",
    "setobjectsubpriority",
    "setobjectpriority",
    "resetobjectsubpriority",
    "resetobjectpriority",
];

/// The game's own commands that take a map, then a door, a place or both.
const WARPS: &[&str] = &[
    "warp",
    "warpsilent",
    "warpdoor",
    "warphole",
    "warpteleport",
    "warpteleport2",
    "warpwalk",
    "warpspinenter",
    "warpspinenterfaceup",
    "warpmossdeepgym",
    "warpwhitefade",
    "warpmuted",
    "warpsootopolislegend",
    "warplavaridge",
    "warpmuddyslope",
    "setwarp",
    "setdynamicwarp",
    "setdivewarp",
    "setholewarp",
    "setescapewarp",
    "formatwarp",
];

/// Lines that only give a name a value or choose what is built.
const NAMING: &[&str] = &[
    "const", ".set", ".equ", ".equiv", ".macro", ".endm", ".include",
];

/// Lines that write numbers as they are. Someone's number takes more than one byte.
const DATA: &[&str] = &[
    ".2byte", ".hword", ".short", ".byte", ".word", ".4byte", ".int",
];

pub(super) fn is_neither(name: &str) -> bool {
    static ALL: LazyLock<BTreeSet<&str>> = LazyLock::new(|| NEITHER.split_whitespace().collect());
    ALL.contains(name)
}

pub(super) fn moves_someone(name: &str) -> bool {
    MOVERS.contains(&&*name.replace('_', ""))
}

pub(super) fn warps_somewhere(name: &str) -> bool {
    WARPS.contains(&name)
}

pub(super) fn is_naming(name: &str) -> bool {
    NAMING.contains(&name) || name.starts_with(".if") || name.starts_with(".else")
}

pub(super) fn is_data(name: &str) -> bool {
    DATA.contains(&name)
}

/// Whether a name says it numbers something other than a person.
pub(super) fn is_other_kind(name: &str) -> bool {
    const KINDS: &[&str] = &[
        "ITEM_",
        "FLAG_",
        "VAR_",
        "SPECIES_",
        "MOVE_",
        "TRAINER_",
        "SE_",
        "MUS_",
        "MSGBOX_",
        "STD_",
        "MULTI_",
        "METATILE_",
        "WEATHER_",
        "DIR_",
        "FADE_",
        "TRUE",
        "FALSE",
        "NULL",
    ];
    KINDS.iter().any(|kind| name.starts_with(kind))
}
