using System;

namespace Acme.Members;

public interface ICountable
{
    int Count { get; }
}

public interface IIndexed
{
    string this[int index] { get; }
}

public interface INotify
{
    event Action? Changed;
}

/// <summary>Exercises every C# member kind and excluded members.</summary>
public class Widget : IDisposable, ICountable, IIndexed, INotify
{
    /// <summary>Placeholder token kept in constant signature.</summary>
    public const string Placeholder = "{input}";

    public static readonly int DefaultLimit = 64;

    public Widget() {}

    public Widget(int capacity) {}

    ~Widget() {}

    public string Title { get; private set; } = "";

    public int Length => Title.Length;

    public string this[int index]
    {
        get { return Title; }
        set { Title = value; }
    }

    public string this[string key, int offset] => key;

    public event EventHandler? Updated;

    public event Action? Closed
    {
        add { }
        remove { }
    }

    public void Resize(int width, int height) {}

    public void Resize(int uniform) {}

    // Explicit interface implementations must be omitted.
    void IDisposable.Dispose() {}
    int ICountable.Count => 0;
    string IIndexed.this[int index] => "";
    event Action? INotify.Changed
    {
        add { }
        remove { }
    }
}
