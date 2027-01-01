//! Made-up event macros that write their numbers out, as a real project's do.

pub(super) const FULL: &str = r#"
	.macro nop
	.byte 0x00
	.endm
	.macro end
	.byte 0x02
	.endm
	.macro return
	.byte 0x03
	.endm
	.macro call destination:req
	.byte 0x04
	.4byte \destination
	.endm
	.macro goto destination:req
	.byte 0x05
	.4byte \destination
	.endm
	.macro goto_if condition:req, destination:req
	.byte 0x06, \condition
	.4byte \destination
	.endm
	.macro setvar destination:req, value:req
	.byte 0x16
	.2byte \destination
	.2byte \value
	.endm
	.macro copyvar destination:req, source:req
	.byte 0x19
	.2byte \destination
	.2byte \source
	.endm
	.macro compare_var_to_value var:req, value:req
	.byte 0x21
	.2byte \var
	.2byte \value
	.endm
	.macro compare_var_to_var var1:req, var2:req
	.byte 0x22
	.2byte \var1
	.2byte \var2
	.endm
	.macro compare var:req, arg:req
	.if \arg >= 0x4000
	compare_var_to_var \var, \arg
	.else
	compare_var_to_value \var, \arg
	.endif
	.endm
	.macro goto_if_eq var:req, arg, dest
	.ifb \dest
	goto_if 1, \var
	.else
	compare \var, \arg
	goto_if 1, \dest
	.endif
	.endm
	.macro special function:req
	.byte 0x25
	.2byte SPECIAL_\function
	.endm
	.macro waitstate
	.byte 0x27
	.endm
	.macro delay time:req
	.byte 0x28
	.2byte \time
	.endm
	.macro setflag flag:req
	.byte 0x29
	.2byte \flag
	.endm
	.macro checkflag flag:req
	.byte 0x2b
	.2byte \flag
	.endm
	.macro goto_if_set flag:req, dest:req
	checkflag \flag
	goto_if 1, \dest
	.endm
	.macro playse song_id:req
	.byte 0x2f
	.2byte \song_id
	.endm
	.macro playbgm song_id:req, save_song:req
	.byte 0x33
	.2byte \song_id
	.byte \save_song
	.endm
	.macro map id:req
	.byte \id >> 8
	.byte \id & 0xff
	.endm
	.macro formatwarp map:req, a, b, c
	map \map
	.ifb \a
	.byte 255
	.2byte -1, -1
	.else
	.ifb \b
	.byte \a
	.2byte -1, -1
	.endif
	.ifb \c
	.byte 255
	.2byte \a
	.2byte \b
	.else
	.byte \a
	.2byte \b
	.2byte \c
	.endif
	.endif
	.endm
	.macro warp map:req, a, b, c
	.byte 0x39
	formatwarp \map, \a, \b, \c
	.endm
	.macro warpsilent map:req, a, b, c
	.byte 0x3a
	formatwarp \map, \a, \b, \c
	.endm
	.macro setwarp map:req, a, b, c
	.byte 0x3e
	formatwarp \map, \a, \b, \c
	.endm
	.macro additem item:req, quantity=1
	.byte 0x44
	.2byte \item
	.2byte \quantity
	.endm
	.macro giveitem item:req, amount=1
	setvar VAR_0x8000, \item
	setvar VAR_0x8001, \amount
	callstd 1
	.endm
	.macro callstd function:req
	.byte 0x09, \function
	.endm
	.macro loadword destIndex:req, value:req
	.byte 0x0f, \destIndex
	.4byte \value
	.endm
	.macro msgbox text:req, type=MSGBOX_DEFAULT
	loadword 0, \text
	callstd \type
	.endm
	.macro applymovement localId:req, movements:req, map
	.ifb \map
	.byte 0x4f
	.2byte \localId
	.4byte \movements
	.else
	.byte 0x50
	.2byte \localId
	.4byte \movements
	map \map
	.endif
	.endm
	.macro waitmovement localId:req, map
	.ifb \map
	.byte 0x51
	.2byte \localId
	.else
	.byte 0x52
	.2byte \localId
	map \map
	.endif
	.endm
	.macro removeobject localId:req, map
	.ifb \map
	.byte 0x53
	.2byte \localId
	.else
	.byte 0x54
	.2byte \localId
	map \map
	.endif
	.endm
	.macro faceplayer
	.byte 0x5a
	.endm
	.macro trainerbattle type:req, trainer:req, local_id:req, pointer1:req, pointer2
	.byte 0x5c, \type
	.2byte \trainer
	.2byte \local_id
	.4byte \pointer1
	.ifnb \pointer2
	.4byte \pointer2
	.endif
	.endm
	.macro trainerbattle_single trainer:req, intro:req, lose:req
	trainerbattle 0, \trainer, 0, \intro, \lose
	.endm
	.macro trainerbattle_no_intro trainer:req, lose_text:req
	trainerbattle 3, \trainer, 0, \lose_text
	.endm
	.macro lock
	.byte 0x6a
	.endm
	.macro release
	.byte 0x6c
	.endm
	.macro multichoice x:req, y:req, list:req, ignoreBPress:req
	.byte 0x6f, \x, \y, \list, \ignoreBPress
	.endm
	.macro setwildbattle species:req, level:req, item=ITEM_NONE
	.byte 0xb6
	.2byte \species
	.byte \level
	.2byte \item
	.endm
	.macro dowildbattle
	.byte 0xb7
	.endm
	.macro switch var:req
	copyvar VAR_0x8000, \var
	.endm
	.macro case condition:req, dest:req
	compare VAR_0x8000, \condition
	goto_if 1, \dest
	.endm
	.macro map_script type:req, script:req
	.byte \type
	.4byte \script
	.endm
	.macro map_script_2 var:req, value:req, script:req
	.2byte \var
	.2byte \value
	.4byte \script
	.endm
"#;
