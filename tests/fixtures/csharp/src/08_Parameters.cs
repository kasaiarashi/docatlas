using System;
using System.Collections.Generic;
using System.Diagnostics.CodeAnalysis;

namespace Acme.Parameters;

/// <summary>Exercises parameter modifiers, extension methods, defaults, and attributes.</summary>
public static class ParamShowcase
{
    public static bool TryParse(
        [NotNullWhen(true)] this string input,
        ref int cursor,
        out string token,
        in ReadOnlySpan<char> delimiters,
        int maxLength = 128,
        [NotNull] params string[] tags)
    {
        token = input;
        return true;
    }

    public static void ProcessTuples((int Row, int Col) cell, Dictionary<string, int[]>? lookup = null) {}
}
