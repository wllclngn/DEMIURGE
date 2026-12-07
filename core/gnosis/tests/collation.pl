#!/usr/bin/perl
#
# collation.pl -- GNOSIS's order of names, held to the Unicode Collation
# Algorithm by the implementation of it in Perl's own core.
#
# GNOSIS orders names by keys of its own (src/keys.rs), and the Latin letters
# in them, and the marks they carry, by a table of its own (src/latin.rs):
# Each as the algorithm's default table, DUCET, weighs it, which is Unicode's
# root collation. The table is this suite's to print. Unicode::Collate is a
# second implementation of the algorithm, in a second language, and shares
# none of the first one's blind spots: It chooses the names GNOSIS is asked to
# order and judges the order that comes back, at the algorithm's first two
# levels, the letters and then their marks. Case, numbers and the other
# scripts are GNOSIS's own, and tests/keys.rs's.
#
#     perl collation.pl --names    the names GNOSIS is asked to order
#     perl collation.pl --table    the table src/latin.rs holds
#     perl collation.pl < names    TAP: whether the names, in the order GNOSIS
#                                  gives them, are in root collation's
#
# tests/collation.rs runs it with the names in GNOSIS's order.

use strict;
use warnings;
use List::Util qw(min);
use Test::More;
use Unicode::Collate;
use Unicode::Normalize qw(NFD);
use Unicode::UCD qw(charinfo);

binmode $_, ':encoding(UTF-8)' for \*STDIN, \*STDOUT, \*STDERR;
binmode Test::More->builder->$_, ':encoding(UTF-8)' for qw(output failure_output todo_output);

# Root collation's first two levels, punctuation weighed rather than passed
# over, as CLDR's root has it.
my $root = Unicode::Collate->new(level => 2, variable => 'non-ignorable');

# A text's weights at the first level, its letters, and at the second, its
# marks. A sort key is the one, a zero and the other.
sub weights {
    my @weights = unpack 'n*', $root->getSortKey(shift);
    my (@letters, @marks);
    push @letters, shift @weights while @weights && $weights[0];
    shift @weights;
    push @marks, shift @weights while @weights && $weights[0];
    return (\@letters, \@marks);
}

my @scalars = grep { $_ < 0xD800 || $_ > 0xDFFF } 0x80 .. 0x1FFFF;

my %letter;    # an ASCII letter's weight -> the letter
for my $letter ('a' .. 'z') {
    my ($letters) = weights($letter);
    $letter{ $letters->[0] } = $letter;
}
my @alphabet = sort { $a <=> $b } keys %letter;
my $unmarked = (weights('a'))[1]->[0];

# Whether root collation knows a character: One it was made before is
# weighed by where it is in Unicode, past every letter it knows.
sub known {
    return !grep { $_ >= 0xFB00 && $_ <= 0xFBFF } @{ (weights(shift))[0] };
}

# The lowercase Latin letters beyond ASCII root collation knows.
my @latin = grep {
    my $c = chr;
    $c =~ /\p{Script=Latin}/ && $c =~ /\p{Ll}/ && known($c);
} @scalars;

# The marks those letters carry, and the combining marks root collation weighs
# as one of them and as nothing else.
my %carried;
for my $cp (@latin) {
    $carried{$_} = 1 for grep { $_ != $unmarked } @{ (weights(chr $cp))[1] };
}
my @marks = grep {
    my $c = chr;
    $c =~ /\p{Mn}/ && do {
        my ($letters, $marks) = weights($c);
        !@$letters && @$marks == 1 && $carried{ $marks->[0] };
    };
} grep { $_ >= 0x300 } @scalars;

sub names {
    my (%seen, @names);
    my $add = sub { $seen{$_}++ or push @names, $_ for @_ };
    my @letters = ('a' .. 'z', map { chr } @latin);
    # Each letter alone, written whole and as its letter and marks, and its
    # capital where it has one of its own that root collation knows.
    for my $letter (@letters) {
        $add->($letter, NFD($letter));
        my $capital = uc $letter;
        $add->($capital, NFD($capital)) if length $capital == 1 && $capital ne $letter && lc $capital eq $letter && known($capital);
    }
    # Every two ASCII letters: What a letter of its own must follow, and come
    # before.
    for my $first ('a' .. 'z') {
        $add->(map { "$first$_" } 'a' .. 'z');
    }
    # Two letters of one weight, and the letters each letter written for two
    # or three stands for: Names only their marks tell apart.
    my %group;
    for my $letter (@letters) {
        my ($weights) = weights($letter);
        push @{ $group{ $weights->[0] } }, $letter if @$weights == 1;
    }
    for my $weight (sort { $a <=> $b } keys %group) {
        my $group = $group{$weight};
        for my $first (@$group) {
            $add->(map { "$first$_" } @$group);
        }
    }
    for my $cp (@latin) {
        my ($weights) = weights(chr $cp);
        next if @$weights < 2 || grep { !$group{$_} } @$weights;
        my @made = ('');
        for my $weight (@$weights) {
            @made = map { my $made = $_; map { "$made$_" } @{ $group{$weight} } } @made;
        }
        $add->(@made);
    }
    # And names of two to four letters of any of them, whole and as their
    # letters and marks.
    srand 1;
    for (1 .. 4000) {
        my $name = join '', map { $letters[ rand @letters ] } 1 .. 2 + int rand 3;
        $add->($name, NFD($name));
    }
    return @names;
}

if (@ARGV && $ARGV[0] eq '--names') {
    print "$_\n" for names();
    exit 0;
}

if (@ARGV && $ARGV[0] eq '--table') {
    # A mark is written as a capital, then a small letter, in the order root
    # collation weighs them; a letter's own weight with no mark as a 0.
    my @carried = sort { $a <=> $b } keys %carried;
    die "more marks than letters to write them by\n" if @carried > 52;
    my %code = ($unmarked => '0');
    @code{@carried} = ('A' .. 'Z', 'a' .. 'z')[ 0 .. $#carried ];

    # A letter root collation orders as one of its own is the letter it
    # follows, then a byte from 128 for its place among those after that one.
    my (%own, %after);
    my %weights = map { $_ => 1 } grep { !exists $letter{$_} } map { @{ (weights(chr))[0] } } @latin;
    for my $weight (sort { $a <=> $b } keys %weights) {
        my ($before) = grep { $_ < $weight } reverse @alphabet;
        die sprintf("a letter of its own before a: %04X\n", $weight) unless defined $before;
        my $place = $after{ $letter{$before} }++;
        die "more than 64 letters of their own after $letter{$before}\n" if $place >= 64;
        $own{$weight} = $letter{$before} . chr(0x80 + $place);
    }

    my @legend = map {
        my $weight = $_;
        my ($mark) = grep { (weights(chr))[1]->[0] == $weight } @marks;
        my $what = defined $mark
            ? lc(charinfo($mark)->{name} =~ s/^COMBINING //r =~ s/ ACCENT//r)
            : 'as in ' . join(' ', map { chr } grep { grep { $_ == $weight } @{ (weights(chr))[1] } } @latin);
        "$code{$weight} $what";
    } @carried;
    my $line = '// Marks, as root collation weighs them:';
    for my $entry (@legend) {
        if (length($line) + length($entry) + 2 > 80) {
            print "$line\n";
            $line = '//';
        }
        $line .= ' ' . $entry . ($entry eq $legend[-1] ? '.' : ',');
    }
    print "$line\n";

    print "static LATIN: &[(char, &[u8], &[u8])] = &[\n";
    my $bytes = sub { 'b"' . join('', map { ord() < 0x80 ? $_ : sprintf '\\x%02x', ord } split //, shift) . '"' };
    $line = '   ';
    for my $cp (sort { $a <=> $b } @latin, @marks) {
        my $c = chr $cp;
        my ($letters, $marks) = weights($c);
        my $entry = sprintf '(%s, %s, %s),',
            $c =~ /\p{Mn}/ ? sprintf("'\\u{%x}'", $cp) : "'$c'",
            $bytes->(join '', map { $letter{$_} // $own{$_} } @$letters),
            $bytes->(join '', map { $code{$_} } @$marks);
        if (length($line) + length($entry) + 1 > 100) {
            print "$line\n";
            $line = '   ';
        }
        $line .= " $entry";
    }
    print "$line\n];\n";
    exit 0;
}

my @asked = names();
chomp(my @got = <STDIN>);
plan tests => 3;

my %count;
$count{$_}++ for @asked;
$count{$_}-- for @got;
my @off = grep { $count{$_} } keys %count;
is(scalar @off, 0, 'every name asked about comes back, and once')
    or diag(map { "$_ came back " . ($count{$_} > 0 ? 'fewer times' : 'more times') . " than asked\n" } @off[ 0 .. min(9, $#off) ]);

sub shown {
    my $name = shift;
    return "$name (" . join(' ', map { sprintf 'U+%04X', ord } split //, $name) . ')';
}

my $letters = Unicode::Collate->new(level => 1, variable => 'non-ignorable');
for ([$letters, 'its letters'], [$root, 'its letters and then its marks']) {
    my ($collation, $by) = @$_;
    my @keys = map { $collation->getSortKey($_) } @got;
    my @wrong = grep { $keys[ $_ - 1 ] gt $keys[$_] } 1 .. $#keys;
    is(scalar @wrong, 0, "each name is at or after the one before it, by $by")
        or diag(map { shown($got[ $_ - 1 ]) . ' before ' . shown($got[$_]) . "\n" } @wrong[ 0 .. min(19, $#wrong) ]);
}
diag('Unicode::Collate here weighs by UCA ' . $root->version . ': `perl tests/collation.pl --table` prints the table src/latin.rs would hold by it')
    unless Test::More->builder->is_passing;
