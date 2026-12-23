# fish completion for localsend
complete -c localsend -s h -l help -d 'Show the help'
complete -c localsend -l version -d 'Print the version'
complete -c localsend -l hidden -d 'Start in the tray, without showing the window'
complete -c localsend -s v -l verbose -d 'Log more to the standard error'
complete -c localsend -l self-test -d 'Build the whole UI without showing it and exit'
complete -c localsend -l screenshot -x -a 'receive send settings settings-general settings-receive settings-send settings-network settings-other interfaces history request options progress web about changelog device verify troubleshoot debug logs' -d 'Render a page with sample data to a PNG file'
