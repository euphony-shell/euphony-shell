[[ -o interactive && $TERM_PROGRAM == euphony-core ]] || return 0

autoload -Uz add-zsh-hook
typeset -g _euphony_runs=

_euphony_begins() {
    emulate -L zsh
    local -a words=(${(z)1})
    while [[ $words[1] == (*=*|sudo|env|time|command|exec|nohup|nice) ]]; do
        shift words
    done
    local name=${words[1]:t}
    if [[ -n $words[2] && $words[2] != *[^a-z]* ]]; then
        name+=" $words[2]"
    fi
    name=${name//[^a-zA-Z0-9._+ -]/}
    _euphony_runs=1
    printf '\e]133;C;cmdline_url=%s\a' ${name// /%20}
}

_euphony_ends() {
    local result=$?
    [[ -n $_euphony_runs ]] || return 0
    _euphony_runs=
    printf '\e]133;D;%d\a\e]133;A\a' $result
}

add-zsh-hook preexec _euphony_begins
add-zsh-hook precmd _euphony_ends
