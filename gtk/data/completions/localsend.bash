# bash completion for localsend
_localsend() {
    local cur prev
    cur=${COMP_WORDS[COMP_CWORD]}
    prev=${COMP_WORDS[COMP_CWORD-1]}
    if [[ $prev == --screenshot ]]; then
        COMPREPLY=($(compgen -W 'receive send settings settings-general settings-receive settings-send settings-network settings-other interfaces history request options progress web about changelog device verify troubleshoot debug logs' -- "$cur"))
        return
    fi
    if [[ $cur == -* ]]; then
        COMPREPLY=($(compgen -W '--hidden --verbose --help --version --self-test --screenshot' -- "$cur"))
        return
    fi
    compopt -o filenames 2>/dev/null
    COMPREPLY=($(compgen -f -- "$cur"))
}
complete -F _localsend localsend
