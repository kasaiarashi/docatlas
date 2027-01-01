using System;

namespace Acme.Types;

/// <summary>Callback invoked when an item is processed.</summary>
public delegate void ProgressHandler(int completed, int total);

/// <summary>Generic transformation delegate.</summary>
public delegate TOut Transform<in TIn, out TOut>(TIn input)
    where TIn : notnull;

/// <summary>Bit flags for file access modes.</summary>
[Flags]
public enum AccessFlags : ushort
{
    /// <summary>No permissions.</summary>
    None = 0,
    /// <summary>Read access.</summary>
    Read = 1,
    /// <summary>Write access.</summary>
    Write = 2,
}

/// <summary>Host type declaring a nested delegate.</summary>
public class Dispatcher
{
    /// <summary>Nested delegate type.</summary>
    public delegate bool Filter(string topic);
}
