#!/bin/bash
t() {
    if [ $# -eq 0 ]; then
        RESULT=$(proton-t interactive)
        if [ -n "$RESULT" ]; then
            [ "$_PT_ECHO" = "1" ] && echo "$RESULT"
            cd "$RESULT"
        fi
        return
    fi
    [ "$1" = "-" ] && { cd -; return; }
    [ "$1" = ".." ] && { cd ..; return; }

    RESULT=$(proton-t query "$@")
    if [ -n "$RESULT" ]; then
        [ "$_PT_ECHO" = "1" ] && echo "$RESULT"
        cd "$RESULT"
    else
        echo "proton-t: no match found for '$*'"
        return 1
    fi
}

ti() {
    RESULT=$(proton-t explore "$@")
    if [ -n "$RESULT" ]; then
        [ "$_PT_ECHO" = "1" ] && echo "$RESULT"
        cd "$RESULT"
    fi
}

_proton_t_chpwd() {
    if command -v proton-t >/dev/null 2>&1; then
        proton-t add "$(pwd)"
    fi
}

_proton_t_complete() {
    local args=("${COMP_WORDS[@]:1:COMP_CWORD}")
    local cur=${COMP_WORDS[COMP_CWORD]}
    local completions

    if [ ${#args[@]} -eq 0 ]; then
        completions=$(proton-t complete "$cur")
    else
        completions=$(proton-t complete "${args[@]}")
    fi

    mapfile -t COMPREPLY < <(printf '%s\n' "$completions" | sed '/^$/d')
}

if [ -n "$BASH_VERSION" ]; then
    _PROTON_T_LAST_HIST_NUM=""

    _proton_t_record_bash_history() {
        [ "${PROTON_T_AUTOSUGGEST:-1}" = "0" ] && return
        local entry num cmd
        entry=$(HISTTIMEFORMAT='' history 1 2>/dev/null)
        [ -z "$entry" ] && return
        num=${entry%%[^ 0-9]*}
        num=${num// /}
        if [ -n "$num" ] && [ "$num" != "$_PROTON_T_LAST_HIST_NUM" ]; then
            _PROTON_T_LAST_HIST_NUM="$num"
            cmd=$(printf '%s' "$entry" | sed -E 's/^[[:space:]]*[0-9]+[[:space:]]*//')
            if [ -n "$cmd" ] && command -v proton-t >/dev/null 2>&1; then
                (proton-t history-add --cwd "$PWD" -- "$cmd" >/dev/null 2>&1 &) >/dev/null 2>&1
            fi
        fi
    }

    _proton_t_prompt_command() {
        local exit_status=$?
        if [ "$PWD" != "$_PROTON_T_LAST_PWD" ]; then
            _proton_t_chpwd
            _PROTON_T_LAST_PWD="$PWD"
        fi
        _proton_t_record_bash_history
        return $exit_status
    }
    if [[ "$PROMPT_COMMAND" != *_proton_t_prompt_command* ]]; then
        PROMPT_COMMAND="_proton_t_prompt_command${PROMPT_COMMAND:+; $PROMPT_COMMAND}"
    fi

    _PROTON_T_LAST_PWD="$PWD"
    _proton_t_chpwd
    complete -F _proton_t_complete t

    if [ "${PROTON_T_AUTOSUGGEST:-1}" != "0" ] && [[ $- == *i* ]]; then
        _proton_t_bash_accept_or_forward() {
            if [ "$READLINE_POINT" -lt "${#READLINE_LINE}" ]; then
                READLINE_POINT=$((READLINE_POINT + 1))
                return
            fi
            if [ -n "$READLINE_LINE" ] && command -v proton-t >/dev/null 2>&1; then
                local suggestion
                suggestion=$(proton-t suggest --cwd "$PWD" -- "$READLINE_LINE" 2>/dev/null)
                if [ -n "$suggestion" ] && [[ "$suggestion" == "$READLINE_LINE"* ]]; then
                    READLINE_LINE="$suggestion"
                    READLINE_POINT=${#READLINE_LINE}
                fi
            fi
        }
        bind -x '"\e[C": _proton_t_bash_accept_or_forward' 2>/dev/null
        bind -x '"\eOC": _proton_t_bash_accept_or_forward' 2>/dev/null
    fi
elif [ -n "$ZSH_VERSION" ]; then
    autoload -U add-zsh-hook; add-zsh-hook chpwd _proton_t_chpwd; _proton_t_chpwd
    
    _proton_t_zsh_complete() {
        local -a matches
        matches=(${(f)"$(proton-t complete "${words[@]:1}")"})
        _describe 'directories' matches
    }
    compdef _proton_t_zsh_complete t

    if [ "${PROTON_T_AUTOSUGGEST:-1}" != "0" ] && [[ -o interactive ]]; then
        _PROTON_T_LAST_BUFFER=""
        _PROTON_T_SUGGEST_HL=""

        _proton_t_preexec() {
            local cmd="$1"
            if [[ -n "$cmd" && "$cmd" != [[:space:]]* ]] && command -v proton-t >/dev/null 2>&1; then
                (proton-t history-add --cwd "$PWD" -- "$cmd" >/dev/null 2>&1 &) >/dev/null 2>&1
            fi
        }
        add-zsh-hook preexec _proton_t_preexec

        _proton_t_autosuggest_remove_hl() {
            if [[ -n "$_PROTON_T_SUGGEST_HL" ]]; then
                local -a new_hl
                local entry
                for entry in "${region_highlight[@]}"; do
                    if [[ "$entry" != "$_PROTON_T_SUGGEST_HL" ]]; then
                        new_hl+=("$entry")
                    fi
                done
                region_highlight=("${new_hl[@]}")
                _PROTON_T_SUGGEST_HL=""
            fi
        }

        _proton_t_autosuggest_redraw() {
            _proton_t_autosuggest_remove_hl

            if [[ -z "$BUFFER" || $CURSOR -ne $#BUFFER || "$BUFFER" == *$'\n'* ]]; then
                POSTDISPLAY=""
                _PROTON_T_LAST_BUFFER=""
                return
            fi

            if [[ "$BUFFER" != "$_PROTON_T_LAST_BUFFER" ]]; then
                _PROTON_T_LAST_BUFFER="$BUFFER"
                local suggestion
                suggestion=$(proton-t suggest --cwd "$PWD" -- "$BUFFER" 2>/dev/null)
                if [[ -n "$suggestion" && "$suggestion" == "$BUFFER"* && "$suggestion" != "$BUFFER" ]]; then
                    POSTDISPLAY="${suggestion#$BUFFER}"
                else
                    POSTDISPLAY=""
                fi
            fi

            if [[ -n "$POSTDISPLAY" ]]; then
                _PROTON_T_SUGGEST_HL="$#BUFFER $(($#BUFFER + $#POSTDISPLAY)) ${PROTON_T_AUTOSUGGEST_STYLE:-fg=8}"
                region_highlight+=("$_PROTON_T_SUGGEST_HL")
            fi
        }

        _proton_t_autosuggest_clear() {
            _proton_t_autosuggest_remove_hl
            POSTDISPLAY=""
            _PROTON_T_LAST_BUFFER=""
        }

        _proton_t_autosuggest_accept_or_forward() {
            if [[ -n "$POSTDISPLAY" && $CURSOR -eq $#BUFFER ]]; then
                _proton_t_autosuggest_remove_hl
                BUFFER+="$POSTDISPLAY"
                CURSOR=$#BUFFER
                POSTDISPLAY=""
                _PROTON_T_LAST_BUFFER="$BUFFER"
            else
                zle .forward-char
            fi
        }

        _proton_t_autosuggest_accept_or_eol() {
            if [[ -n "$POSTDISPLAY" && $CURSOR -eq $#BUFFER ]]; then
                _proton_t_autosuggest_remove_hl
                BUFFER+="$POSTDISPLAY"
                CURSOR=$#BUFFER
                POSTDISPLAY=""
                _PROTON_T_LAST_BUFFER="$BUFFER"
            else
                zle .end-of-line
            fi
        }

        autoload -Uz add-zle-hook-widget
        zle -N _proton_t_autosuggest_accept_or_forward
        zle -N _proton_t_autosuggest_accept_or_eol
        add-zle-hook-widget line-pre-redraw _proton_t_autosuggest_redraw
        add-zle-hook-widget line-finish _proton_t_autosuggest_clear

        bindkey '^[[C' _proton_t_autosuggest_accept_or_forward
        bindkey '^[OC' _proton_t_autosuggest_accept_or_forward
        [[ -n "${terminfo[kcuf1]}" ]] && bindkey "${terminfo[kcuf1]}" _proton_t_autosuggest_accept_or_forward
        bindkey '^[[F' _proton_t_autosuggest_accept_or_eol
        bindkey '^[OF' _proton_t_autosuggest_accept_or_eol
        [[ -n "${terminfo[kend]}" ]] && bindkey "${terminfo[kend]}" _proton_t_autosuggest_accept_or_eol
    fi
fi
