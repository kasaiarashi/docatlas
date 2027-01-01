// Copyright (c) 2026 Acme Corp.
// SPDX-License-Identifier: MIT

namespace Acme.Docs;

/// <summary>
/// Demonstrates all XML doc comment tags and fallback rules.
/// </summary>
public class DocShowcase
{
    /// <param name="key">Lookup key in <c>UTF-8</c>.</param>
    /// <typeparam name="T">Decoded result type.</typeparam>
    /// <returns>The decoded <see cref="T:Acme.Generics.Result"/> value.</returns>
    /// <remarks>
    /// Checks <paramref name="key"/> and verifies <c>a &lt; b &amp;&amp; c &gt; 0</c>.
    /// <para>Entity test: &quot;quoted&quot; &amp; &#65;.</para>
    /// </remarks>
    /// <summary>Reads a typed setting.</summary>
    /// <exception cref="T:System.Collections.Generic.KeyNotFoundException">When <paramref name="key"/> is missing.</exception>
    /// <example>
    /// <code>
    /// var value = showcase.Read&lt;int&gt;("port");
    /// </code>
    /// </example>
    public T Read<T>(string key) => default!;

    /// <inheritdoc/>
    public override string ToString() => "DocShowcase";

    // Plain slash comment used when no XML doc comment is present.
    // Second line of the fallback comment.
    public void PlainFallback() {}

    // Ignored plain comment because XML doc comment wins.
    /// <summary>XML comment wins over plain slash comment.</summary>
    public void XmlWins() {}

    /// <summary>Damaged <b>XML &amp; unclosed <see cref="Foo
    public void DamagedXml() {}

    // Copyright (c) 2026 Acme Corp.
    // SPDX-License-Identifier: MIT
    public void SkippedHeaderOnly() {}
}
