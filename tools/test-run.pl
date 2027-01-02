#!/usr/bin/env perl
@run = @ARGV;
@passed = qw(HUP INT QUIT TERM ALRM USR1 USR2);
die "usage: test-run.pl program [argument...]\n" unless @run;

sub become {
    $SIG{FPE} = "DEFAULT";
    exec { $run[0] } @run;
    print STDERR "test-run.pl: $run[0]: $!\n";
    exit 126;
}

become() unless $run[0] =~ /-[0-9a-f]{16}\z/;
become() if $ENV{NEXTEST} || ($ENV{TMPDIR} || "") =~ m{/nlt\.[A-Za-z0-9]{6}/*\z};

($helper = $0) =~ s{[^/]*\z}{test-temp.sh};
pipe($read, $write) or become();
$child = fork();
become() unless defined $child;
if (!$child) {
    close $write;
    $told = <$read>;
    exit 1 unless defined $told && $told =~ /\n\z/;
    chomp $told;
    $ENV{TMPDIR} = $told if $told ne "";
    become();
}
close $read;
for $name (@passed) {
    $SIG{$name} = sub { kill $_[0], $child };
}
$SIG{PIPE} = "IGNORE";
$folder = "";
if (open($answer, "-|", "sh", $helper, $child, "marked")) {
    $line = <$answer>;
    close $answer;
    ($folder) = ($line || "") =~ /\A(.+)\n/;
}
syswrite $write, "$folder\n";
close $write;
waitpid $child, 0;
$status = $?;
$SIG{$_} = "IGNORE" for @passed;
system "sh", $helper, "--remove", $folder if $folder;
if ($status & 127) {
    $SIG{$_} = "DEFAULT" for @passed, "PIPE", "FPE";
    kill $status & 127, $$;
    exit 128 + ($status & 127);
}
exit $status >> 8;
