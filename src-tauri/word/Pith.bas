Attribute VB_Name = "PithMain"
'' Pith for Word. Installed by Pith as the global template Pith.dotm;
' do not edit (it is rebuilt from this file on every install).
'
' Source is ASCII only: the Mac VBA editor reads code in a legacy code page.
' Everything shown in Word is English (Pith decision 0006).
'
'' The macro only reads and writes Word. Citation text is computed by Pith:
'   AppleScriptTask -> Pith.scpt -> Pith-bridge.sh -> local Pith service (POST /v1/word).
' Choosing references happens in Pith's citation window (Pith brings Word back to the front).
' Data layout, shared with Pith's engine that edits .docx files directly:
'   inline content control, tag "pith:cite:<id>", content locked
'   block content control, tag "pith:bibliography"
'   custom XML part, namespace urn:pith:citations:v1 (JSON inside)
'
' Office library types (IRibbonControl, CustomXMLParts) are used through Object (late binding):
' the generated VBA project has no references.
Option Explicit

Private Const PITH_NS As String = "urn:pith:citations:v1"
Private Const CITE_PREFIX As String = "pith:cite:"
Private Const BIB_TAG As String = "pith:bibliography"
Private Const APP_TITLE As String = "Pith"

' ---------- ribbon ----------

Public Sub PithRibbonAction(ByVal control As Object)
    Select Case control.ID
        Case "PithAddCitation"
            PithAddEditCitation
        Case "PithAddBibliography"
            PithAddBibliography
        Case "PithRefresh"
            PithRefresh
        Case "PithFromZotero"
            PithFromZotero
        Case "PithOpen"
            PithOpen
        Case "PithFinal"
            PithFinalCopy
    End Select
End Sub

' dynamicMenu getContent: the styles Pith knows (built-in and imported), the current one ticked.
Public Sub PithStyleMenu(ByVal control As Object, ByRef content As Variant)
    Dim lines As Variant, ok As Boolean, i As Long, f() As String, menuXml As String, lbl As String
    menuXml = "<menu xmlns=""http://schemas.microsoft.com/office/2006/01/customui"">"
    If Documents.Count = 0 Then
        menuXml = menuXml & "<button id=""PithStyleNoDoc"" label=""Open a document first"" enabled=""false""/>"
    Else
        lines = BridgeLines("{""cmd"":""styles"",""store"":" & J(StoreXml()) & "}", ok)
        If ok Then
            For i = 1 To UBound(lines)
                f = Split(lines(i), vbTab)
                If f(0) = "Y" Then
                    lbl = U(f(2))
                    If f(3) = "1" Then
                        lbl = ChrW$(&H2713) & " " & lbl
                    Else
                        lbl = "     " & lbl
                    End If
                    menuXml = menuXml & "<button id=""PithStyle" & i & """ label=""" & XmlLabel(lbl) & """ tag=""" & XmlAttr(U(f(1))) & """ onAction=""PithMain.PithStyleChosen""/>"
                End If
            Next i
        Else
            menuXml = menuXml & "<button id=""PithStyleNone"" label=""Pith is not available"" enabled=""false""/>"
        End If
    End If
    content = menuXml & "</menu>"
End Sub

Public Sub PithStyleChosen(ByVal control As Object)
    Dim style As String
    If Not HasDocument() Then Exit Sub
    style = control.Tag
    BeginUndo "Pith Style"
    If DoRefresh(style, "") Then
        On Error Resume Next
        Application.StatusBar = "Pith: citation style changed"
    End If
    EndUndo
End Sub

' dynamicMenu getContent: the formats (school or journal rules) saved in Pith.
Public Sub PithFormatMenu(ByVal control As Object, ByRef content As Variant)
    Dim lines As Variant, ok As Boolean, i As Long, n As Long, f() As String, menuXml As String
    menuXml = "<menu xmlns=""http://schemas.microsoft.com/office/2006/01/customui"">"
    If Documents.Count = 0 Then
        menuXml = menuXml & "<button id=""PithFormatNoDoc"" label=""Open a document first"" enabled=""false""/>"
    Else
        lines = BridgeLines("{""cmd"":""formats""}", ok)
        If ok Then
            For i = 1 To UBound(lines)
                f = Split(lines(i), vbTab)
                If f(0) = "F" Then
                    n = n + 1
                    menuXml = menuXml & "<button id=""PithFormat" & i & """ label=""" & XmlLabel(U(f(1))) & """ tag=""" & XmlAttr(U(f(1))) & """ onAction=""PithMain.PithFormatChosen""/>"
                End If
            Next i
            If n = 0 Then menuXml = menuXml & "<button id=""PithFormatNone"" label=""No formats yet"" enabled=""false""/>"
        Else
            menuXml = menuXml & "<button id=""PithFormatOff"" label=""Pith is not available"" enabled=""false""/>"
        End If
    End If
    content = menuXml & "</menu>"
End Sub

' Pith formats the saved file and writes a copy; this document is only read. The copy is opened
' by Pith on a second request: Word does not take new files while a macro is running, and a file
' opened by a macro would make Word ask for access to it.
Public Sub PithFormatChosen(ByVal control As Object)
    Dim lines As Variant, ok As Boolean, i As Long, f() As String, spec As String, summary As String, copyId As String, msg As String
    Dim review As Boolean
    If Not HasDocument() Then Exit Sub
    spec = control.Tag
    If ActiveDocument.Path = "" Then
        MsgBox "Save this document as a .docx file first.", vbInformation, APP_TITLE
        Exit Sub
    End If
    ' both are checked before asking to save: a refusal must not come after the document was changed
    If InCloud() Then
        MsgBox "Pith formats a file on this Mac. Save a copy of this document on this Mac first, then format that copy.", vbInformation, APP_TITLE
        Exit Sub
    End If
    If LCase$(Right$(ActiveDocument.FullName, 5)) <> ".docx" Then
        MsgBox "Pith formats .docx files only. Save this document as .docx first.", vbInformation, APP_TITLE
        Exit Sub
    End If
    On Error GoTo Failed
    If Not ActiveDocument.Saved Then
        If MsgBox("This document has unsaved changes. Save it now? Pith formats the saved file.", vbOKCancel + vbQuestion, APP_TITLE) <> vbOK Then Exit Sub
        ActiveDocument.Save
        WaitForSave
        If Not ActiveDocument.Saved Then
            MsgBox "This document could not be saved, so it was not formatted.", vbExclamation, APP_TITLE
            Exit Sub
        End If
    End If
    lines = BridgeLines("{""cmd"":""format"",""spec"":" & J(spec) & ",""path"":" & J(ActiveDocument.FullName) & "}", ok)
    If Not ok Then Exit Sub
    For i = 1 To UBound(lines)
        f = Split(lines(i), vbTab)
        If f(0) = "M" Then
            summary = U(f(1))
            review = True
            If UBound(f) >= 2 Then review = (f(2) <> "quiet")
        End If
        If f(0) = "O" Then copyId = U(f(1))
    Next i
    If review Then MsgBox summary, vbInformation, APP_TITLE
    If Not review Then Application.StatusBar = "Formatted. Opening copy..."
    lines = BridgeLines("{""cmd"":""open"",""id"":" & J(copyId) & "}", ok)
    Exit Sub
Failed:
    msg = Err.Description
    MsgBox "Pith could not format this document: " & msg, vbExclamation, APP_TITLE
End Sub

' ---------- bridge ----------

Private Function Bridge(ByVal payload As String) As String
    On Error GoTo NoBridge
    Bridge = AppleScriptTask("Pith.scpt", "pithCall", payload)
    Exit Function
NoBridge:
    Bridge = "ERR" & vbTab & "The Pith bridge is not installed. In Pith, open Settings > Word and click Install."
End Function

' Returns the reply lines; shows the error and returns ok = False when Pith says ERR.
Private Function BridgeLines(ByVal payload As String, ByRef ok As Boolean) As Variant
    Dim res As String
    res = Bridge(payload)
    If Left$(res, 2) = "OK" Then
        ok = True
        BridgeLines = Split(res, vbLf)
    Else
        ok = False
        If Left$(res, 4) = "ERR" & vbTab Then res = Mid$(res, 5)
        If res = "" Then res = "Pith did not answer."
        MsgBox U(res), vbExclamation, APP_TITLE
        BridgeLines = Array()
    End If
End Function

' JSON string literal
Private Function J(ByVal s As String) As String
    Dim c As Long
    s = Replace(s, "\", "\\")
    s = Replace(s, """", "\""")
    s = Replace(s, vbCr, "\r")
    s = Replace(s, vbLf, "\n")
    s = Replace(s, vbTab, "\t")
    For c = 1 To 31
        If InStr(s, Chr$(c)) > 0 Then s = Replace(s, Chr$(c), "\u" & Right$("000" & Hex$(c), 4))
    Next c
    J = """" & s & """"
End Function

'' XML attribute value
Private Function XmlAttr(ByVal s As String) As String
    Dim c As Long
    ' XML has no way to write most control characters: one of them spoils the whole menu
    For c = 0 To 31
        If InStr(1, s, ChrW$(c), vbBinaryCompare) > 0 Then s = Replace(s, ChrW$(c), " ")
    Next c
    s = Replace(s, "&", "&amp;")
    s = Replace(s, "<", "&lt;")
    s = Replace(s, ">", "&gt;")
    XmlAttr = Replace(s, """", "&quot;")
End Function

' The label of a menu item: a single & marks the shortcut key and is not shown, && shows as &.
Private Function XmlLabel(ByVal s As String) As String
    XmlLabel = XmlAttr(Replace(s, "&", "&&"))
End Function

' Undo the reply escaping: \\ \t \n \r
Private Function U(ByVal s As String) As String
    Dim parts() As String, i As Long
    If Len(s) = 0 Then Exit Function
    parts = Split(s, "\\")
    For i = 0 To UBound(parts)
        If InStr(parts(i), "\") > 0 Then
            parts(i) = Replace(parts(i), "\t", vbTab)
            parts(i) = Replace(parts(i), "\n", vbLf)
            parts(i) = Replace(parts(i), "\r", vbCr)
        End If
    Next i
    U = Join(parts, "\")
End Function

' A JSON list of the first n parts (1 To n), already JSON. Joined once: adding to one long string
' again and again is slow in a document with hundreds of citations.
Private Function JsonList(ByRef parts() As String, ByVal n As Long) As String
    If n = 0 Then JsonList = "[]" Else JsonList = "[" & Join(parts, ",") & "]"
End Function

' ---------- document access ----------

' A document opened from OneDrive or SharePoint: its full name is a web address.
Private Function InCloud() As Boolean
    InCloud = InStr(ActiveDocument.FullName, "://") > 0
End Function

Private Function HasDocument() As Boolean
    If Documents.Count = 0 Then
        MsgBox "Open a document first.", vbInformation, APP_TITLE
        Exit Function
    End If
    HasDocument = True
End Function

Private Function StoreXml() As String
    Dim parts As Object
    Set parts = ActiveDocument.CustomXMLParts.SelectByNamespace(PITH_NS)
    If parts.Count > 0 Then StoreXml = parts(parts.Count).XML
End Function

' The new part is added before the old ones go: if adding fails, the document keeps its data.
' (StoreXml reads the last part, so a leftover old part is never read again.)
Private Sub SaveStore(ByVal xml As String)
    Dim parts As Object, olds() As Object, i As Long, n As Long
    Set parts = ActiveDocument.CustomXMLParts.SelectByNamespace(PITH_NS)
    n = parts.Count
    If n > 0 Then
        ReDim olds(1 To n)
        For i = 1 To n
            Set olds(i) = parts(i)
        Next i
    End If
    ActiveDocument.CustomXMLParts.Add xml
    ' the new data is in; an old part that will not go is tried again on the next save
    On Error Resume Next
    For i = 1 To n
        olds(i).Delete
    Next i
End Sub

Private Function IsCitationTag(ByVal t As String) As Boolean
    IsCitationTag = (Left$(t, Len(CITE_PREFIX)) = CITE_PREFIX)
End Function

Private Function CitationIdOf(ByVal t As String) As String
    If IsCitationTag(t) Then CitationIdOf = Mid$(t, Len(CITE_PREFIX) + 1)
End Function

Private Function IsBibliographyTag(ByVal t As String) As Boolean
    IsBibliographyTag = (t = BIB_TAG)
End Function

' One Word undo step for everything a button does. UndoRecord is reached through Object:
' where Word does not have it, the call fails quietly and undo stays step by step.
Private Sub BeginUndo(ByVal title As String)
    Dim app As Object
    On Error Resume Next
    Set app = Application
    app.UndoRecord.StartCustomRecord title
End Sub

Private Sub EndUndo()
    Dim app As Object
    On Error Resume Next
    Set app = Application
    app.UndoRecord.EndCustomRecord
End Sub

' Things to put in reading order (citation controls, Zotero fields), each with a sort key:
' main text = its position; inside a note = the position of the note's reference mark in the
' main text, plus a shift that keeps footnotes before endnotes at the same place.
Private Sub Keep(ByRef keys() As Double, ByRef objs() As Object, ByRef n As Long, ByVal o As Object, ByVal key As Double)
    If n > UBound(keys) Then
        ReDim Preserve keys(0 To n * 2 + 15)
        ReDim Preserve objs(0 To n * 2 + 15)
    End If
    keys(n) = key
    Set objs(n) = o
    n = n + 1
End Sub

' The kept things sorted by key (equal keys stay in the order they were kept).
Private Function Kept(ByRef keys() As Double, ByRef objs() As Object, ByVal n As Long) As Collection
    Dim c As New Collection, i As Long, j As Long, k As Double, t As Object
    For i = 1 To n - 1
        k = keys(i)
        Set t = objs(i)
        j = i - 1
        Do While j >= 0
            If keys(j) <= k Then Exit Do
            keys(j + 1) = keys(j)
            Set objs(j + 1) = objs(j)
            j = j - 1
        Loop
        keys(j + 1) = k
        Set objs(j + 1) = t
    Next i
    For i = 0 To n - 1
        c.Add objs(i)
    Next i
    Set Kept = c
End Function

' Citations of the notes in one story (footnotes or endnotes).
Private Sub KeepNotes(ByVal notes As Object, ByVal shift As Double, ByRef keys() As Double, ByRef objs() As Object, ByRef n As Long)
    Dim note As Object, cc As ContentControl
    For Each note In notes
        For Each cc In note.Range.ContentControls
            If IsCitationTag(cc.Tag) Then Keep keys, objs, n, cc, note.Reference.Start + shift + cc.Range.Start * 0.000000001
        Next cc
    Next note
End Sub

' Pith citations in reading order: main text, footnotes and endnotes.
' Text boxes, headers and footers are not covered (Pith's .docx engine skips them too).
Private Function Citations() As Collection
    Dim cc As ContentControl, keys() As Double, objs() As Object, n As Long
    ReDim keys(0 To 15)
    ReDim objs(0 To 15)
    For Each cc In ActiveDocument.ContentControls
        If IsCitationTag(cc.Tag) Then
            If cc.Range.StoryType = wdMainTextStory Then Keep keys, objs, n, cc, cc.Range.Start
        End If
    Next cc
    KeepNotes ActiveDocument.Footnotes, 0.25, keys, objs, n
    KeepNotes ActiveDocument.Endnotes, 0.5, keys, objs, n
    Set Citations = Kept(keys, objs, n)
End Function

' The bibliography lives in the main text only.
Private Function Bibliographies() As Collection
    Dim c As New Collection, cc As ContentControl
    For Each cc In ActiveDocument.ContentControls
        If IsBibliographyTag(cc.Tag) Then
            If cc.Range.StoryType = wdMainTextStory Then c.Add cc
        End If
    Next cc
    Set Bibliographies = c
End Function

' Pith handles citations in the main text, footnotes and endnotes only.
Private Function Covered(ByVal r As Range) As Boolean
    Select Case r.StoryType
        Case wdMainTextStory, wdFootnotesStory, wdEndnotesStory
            Covered = True
    End Select
End Function

' The Pith citation at the cursor: the cursor is inside it, or the selection covers exactly one
' (clicking the control's title selects the whole control).
Private Function CurrentCitation() As ContentControl
    Dim cc As ContentControl, r As Range
    On Error Resume Next
    Set r = Selection.Range
    Set cc = r.ParentContentControl
    If cc Is Nothing Then
        If r.ContentControls.Count = 1 Then Set cc = r.ContentControls(1)
    End If
    On Error GoTo 0
    If Not cc Is Nothing Then
        If IsCitationTag(cc.Tag) Then Set CurrentCitation = cc
    End If
End Function

' fmt: "len:flags,len:flags" ; flags i b p(sup) d(sub) c(small caps) u
' base: where the text starts; formatting stays in its story (main text or a note).
Private Sub ApplyFormat(ByVal base As Range, ByVal fmt As String)
    Dim segs() As String, i As Long, p As Long, n As Long, f As String, r As Range, pos As Long
    If fmt = "" Then Exit Sub
    pos = base.Start
    Set r = base.Duplicate
    segs = Split(fmt, ",")
    For i = 0 To UBound(segs)
        p = InStr(segs(i), ":")
        n = CLng(Left$(segs(i), p - 1))
        f = Mid$(segs(i), p + 1)
        If n > 0 Then
            r.SetRange pos, pos + n
            r.Font.Italic = (InStr(f, "i") > 0)
            r.Font.Bold = (InStr(f, "b") > 0)
            r.Font.Superscript = (InStr(f, "p") > 0)
            If InStr(f, "d") > 0 Then r.Font.Subscript = True
            r.Font.SmallCaps = (InStr(f, "c") > 0)
            If InStr(f, "u") > 0 Then
                r.Font.Underline = wdUnderlineSingle
            Else
                r.Font.Underline = wdUnderlineNone
            End If
        End If
        pos = pos + n
    Next i
End Sub

Private Sub Relock(cc As ContentControl)
    On Error Resume Next
    cc.LockContents = True
End Sub

' Leaves the control locked also when writing fails; the error goes on to the caller.
Private Sub WriteControl(cc As ContentControl, ByVal txt As String, ByVal fmt As String)
    Dim n As Long, d As String
    cc.LockContents = False
    On Error GoTo Failed
    cc.Range.Text = txt
    ApplyFormat cc.Range, fmt
    cc.LockContents = True
    Exit Sub
Failed:
    n = Err.Number
    d = Err.Description
    Relock cc
    Err.Raise n, , d
End Sub

Private Sub WriteBibliography(cc As ContentControl, texts As Collection, fmts As Collection, ByVal hang As Single)
    Dim i As Long, joined As String, p As Range, n As Long, d As String
    cc.LockContents = False
    On Error GoTo Failed
    For i = 1 To texts.Count
        If i > 1 Then joined = joined & vbCr
        joined = joined & texts(i)
    Next i
    cc.Range.Text = joined
    For i = 1 To texts.Count
        Set p = cc.Range.Paragraphs(i).Range
        ApplyFormat p, fmts(i)
        p.ParagraphFormat.LeftIndent = hang
        p.ParagraphFormat.FirstLineIndent = -hang
    Next i
    If cc.Tag <> BIB_TAG Then cc.Tag = BIB_TAG
    cc.LockContents = True
    Exit Sub
Failed:
    n = Err.Number
    d = Err.Description
    Relock cc
    Err.Raise n, , d
End Sub

Private Function NewId() As String
    Randomize
    NewId = LCase$(Hex$(CLng(Rnd * 2147483647#))) & LCase$(Hex$(CLng(Timer * 1000))) & Format$(Now, "yymmddhhnnss")
End Function

' ---------- refresh ----------

' Sends the citation tags and the document data to Pith, writes back what Pith computed.
' addJson: the citation being inserted ({"citationID":...,"items":[...]}) or "".
Private Function DoRefresh(ByVal style As String, ByVal addJson As String) As Boolean
    Dim ccs As Collection, bibs As Collection, payload As String, lines As Variant, ok As Boolean, i As Long, f() As String
    Dim tags() As String, texts As New Collection, fmts As New Collection, hang As Single
    Dim newStore As String, notes As String, cc As ContentControl, n As Long, msg As String

    On Error GoTo Failed
    Set ccs = Citations()
    ' nothing of Pith in this document: nothing to ask Pith for
    If ccs.Count = 0 And style = "" And addJson = "" Then
        If Bibliographies().Count = 0 Then
            DoRefresh = True
            On Error Resume Next
            Application.StatusBar = "Pith: 0 citation(s) updated"
            Exit Function
        End If
    End If
    If ccs.Count > 0 Then ReDim tags(1 To ccs.Count)
    For Each cc In ccs
        i = i + 1
        tags(i) = J(cc.Tag)
    Next cc
    If addJson = "" Then addJson = "null"
    payload = "{""cmd"":""refresh"",""style"":" & J(style) & ",""add"":" & addJson & _
              ",""tags"":" & JsonList(tags, ccs.Count) & ",""store"":" & J(StoreXml()) & "}"
    lines = BridgeLines(payload, ok)
    If Not ok Then Exit Function

    For i = 1 To UBound(lines)
        f = Split(lines(i), vbTab)
        Select Case f(0)
            Case "B"
                hang = CSng(Val(f(1)))
            Case "E"
                texts.Add U(f(1))
                fmts.Add f(2)
            Case "N"
                notes = notes & U(f(1)) & vbLf
            Case "S"
                newStore = U(f(1))
        End Select
    Next i
    ' The data goes in first: if writing the text stops halfway, every control, also one that
    ' already got its new tag, still finds its data, and the next refresh finishes the job.
    If newStore <> "" Then SaveStore newStore
    Application.ScreenUpdating = False
    For i = 1 To UBound(lines)
        f = Split(lines(i), vbTab)
        If f(0) = "C" Then
            Set cc = ccs(CLng(f(1)) + 1)
            If f(2) <> "" Then cc.Tag = f(2)
            WriteControl cc, U(f(3)), f(4)
            n = n + 1
        End If
    Next i
    Set bibs = Bibliographies()
    For i = 1 To bibs.Count
        WriteBibliography bibs(i), texts, fmts, hang
    Next i
    Application.ScreenUpdating = True
    If notes <> "" Then MsgBox notes, vbInformation, APP_TITLE
    DoRefresh = True
    On Error Resume Next
    Application.StatusBar = "Pith: " & n & " citation(s) updated"
    Exit Function
Failed:
    msg = Err.Description
    ShowScreen
    MsgBox "Pith could not write to this document: " & msg, vbExclamation, APP_TITLE
End Function

Private Sub ShowScreen()
    On Error Resume Next
    Application.ScreenUpdating = True
End Sub

' ---------- commands ----------

Public Sub PithRefresh()
    If Not HasDocument() Then Exit Sub
    BeginUndo "Pith Refresh"
    DoRefresh "", ""
    EndUndo
End Sub

' How many citation controls carry this tag (a copied citation shares its tag until the next refresh).
Private Function TagCount(ByVal t As String) As Long
    Dim ccs As Collection, i As Long
    Set ccs = Citations()
    For i = 1 To ccs.Count
        If ccs(i).Tag = t Then TagCount = TagCount + 1
    Next i
End Function

' Add/Edit Citation. Pith opens its citation window and waits until the user is done.
' Cursor outside a citation: insert a new one. Inside: change its references and pages, or remove it.
Public Sub PithAddEditCitation()
    Dim lines As Variant, ok As Boolean, i As Long, f() As String, items As String, action As String
    Dim cc As ContentControl, cid As String, oldTag As String, msg As String

    If Not HasDocument() Then Exit Sub
    Set cc = CurrentCitation()
    ' also for a citation that is already there: one copied into a text box or a header is not
    ' numbered, and it shares its tag with the original
    If cc Is Nothing Then ok = Covered(Selection.Range) Else ok = Covered(cc.Range)
    If Not ok Then
        MsgBox "Put the cursor in the main text, a footnote or an endnote.", vbInformation, APP_TITLE
        Exit Sub
    End If
    If Not cc Is Nothing Then cid = CitationIdOf(cc.Tag)
    lines = BridgeLines("{""cmd"":""pick"",""edit"":" & J(cid) & ",""store"":" & J(StoreXml()) & "}", ok)
    If Not ok Then Exit Sub
    For i = 1 To UBound(lines)
        f = Split(lines(i), vbTab)
        Select Case f(0)
            Case "P"
                items = U(f(1))
                action = "P"
            Case "D", "X"
                action = f(0)
        End Select
    Next i
    BeginUndo "Pith Citation"
    On Error GoTo Failed
    Select Case action
        Case "P"
            If cc Is Nothing Then
                InsertCitation items
            Else
                ' A copy still shares its tag with the original: the edited one gets its own id,
                ' so the other keeps its references.
                oldTag = cc.Tag
                If TagCount(oldTag) > 1 Then
                    cid = NewId()
                    cc.Tag = CITE_PREFIX & cid
                End If
                If Not DoRefresh("", "{""citationID"":" & J(cid) & ",""items"":" & items & "}") Then Retag cc, oldTag
            End If
        Case "D"
            If Not cc Is Nothing Then
                cc.LockContents = False
                cc.Delete True
                DoRefresh "", ""
            End If
    End Select
    EndUndo
    Exit Sub
Failed:
    msg = Err.Description
    ' a citation that is still there keeps its tag and stays locked
    If Not cc Is Nothing Then
        If oldTag <> "" Then Retag cc, oldTag
        Relock cc
    End If
    EndUndo
    MsgBox "Pith could not change this document: " & msg, vbExclamation, APP_TITLE
End Sub

Private Sub Retag(cc As ContentControl, ByVal t As String)
    On Error Resume Next
    If cc.Tag <> t Then cc.Tag = t
End Sub

' Takes a control that was just added out again; if it will not go, it is at least locked.
Private Sub DropControl(cc As ContentControl)
    On Error Resume Next
    cc.LockContents = False
    cc.Delete True
    cc.LockContents = True
End Sub

Private Sub InsertCitation(ByVal items As String)
    Dim cid As String, rng As Range, cc As ContentControl, n As Long, d As String
    cid = NewId()
    Set rng = Selection.Range
    rng.Collapse wdCollapseEnd
    Set cc = ActiveDocument.ContentControls.Add(wdContentControlRichText, rng)
    On Error GoTo Failed
    cc.Tag = CITE_PREFIX & cid
    cc.Title = APP_TITLE
    cc.Range.Text = ChrW$(&H2026)
    If Not DoRefresh("", "{""citationID"":" & J(cid) & ",""items"":" & items & "}") Then
        DropControl cc
        Exit Sub
    End If
    On Error Resume Next
    Selection.SetRange cc.Range.End + 1, cc.Range.End + 1
    Exit Sub
Failed:
    n = Err.Number
    d = Err.Description
    DropControl cc
    Err.Raise n, , d
End Sub

' ---------- Zotero ----------

' Zotero keeps its document preferences in custom document properties ZOTERO_PREF_1, _2, ...
Private Function ZoteroPrefs() As String
    Dim props As Object, i As Long, s As String
    On Error Resume Next
    Set props = ActiveDocument.CustomDocumentProperties
    For i = 1 To 50
        s = ""
        Err.Clear
        s = props("ZOTERO_PREF_" & i).Value
        If Err.Number <> 0 Then Exit For
        ZoteroPrefs = ZoteroPrefs & s
    Next i
End Function

' A Zotero citation field becomes a Pith citation control around the same text.
Private Sub ZoteroToControl(ByVal fld As Field, ByVal cid As String)
    Dim startPos As Long, n As Long, cc As ContentControl, r As Range
    n = fld.Result.End - fld.Result.Start
    startPos = fld.Code.Start - 1
    Set r = fld.Code.Duplicate
    fld.Unlink
    r.SetRange startPos, startPos + n
    Set cc = ActiveDocument.ContentControls.Add(wdContentControlRichText, r)
    cc.Tag = CITE_PREFIX & cid
    cc.Title = APP_TITLE
    cc.LockContents = True
End Sub

' The Zotero bibliography field becomes an empty paragraph wrapped in the Pith bibliography control
' (Pith fills it on refresh). Whatever followed the field in its last paragraph stays after it.
Private Sub ZoteroBibToControl(ByVal fld As Field)
    Dim startPos As Long, n As Long, para As Range, cc As ContentControl
    n = fld.Result.End - fld.Result.Start
    startPos = fld.Code.Start - 1
    fld.Unlink
    ActiveDocument.Range(startPos, startPos + n).Delete
    ActiveDocument.Range(startPos, startPos).InsertAfter vbCr
    Set para = ActiveDocument.Range(startPos, startPos).Paragraphs(1).Range
    Set cc = ActiveDocument.ContentControls.Add(wdContentControlRichText, para)
    cc.Tag = BIB_TAG
    cc.Title = APP_TITLE
End Sub

' Zotero citation fields of the notes in one story (footnotes or endnotes).
Private Sub KeepZoteroNotes(ByVal notes As Object, ByVal shift As Double, ByRef keys() As Double, ByRef objs() As Object, ByRef n As Long)
    Dim note As Object, fld As Field
    For Each note In notes
        For Each fld In note.Range.Fields
            If InStr(1, fld.Code.Text, "ADDIN ZOTERO_ITEM", vbBinaryCompare) > 0 Then
                Keep keys, objs, n, fld, note.Reference.Start + shift + fld.Code.Start * 0.000000001
            End If
        Next fld
    Next note
End Sub

' Convert Zotero: Pith maps each Zotero citation to a Pith citation (by Zotero item key; references
' not in the Pith library keep the data stored in the document), then the fields become controls.
Public Sub PithFromZotero()
    Dim flds As Collection, fld As Field, bib As Field, code As String, codes As String, i As Long
    Dim keys() As Double, objs() As Object, n As Long
    Dim lines As Variant, ok As Boolean, f() As String, ids() As String, summary As String, newStore As String, msg As String

    If Not HasDocument() Then Exit Sub
    ' in reading order, like Pith's .docx engine: for a reference Pith does not have,
    ' the data stored with its last citation wins on both sides
    ReDim keys(0 To 15)
    ReDim objs(0 To 15)
    For Each fld In ActiveDocument.Fields
        code = fld.Code.Text
        If InStr(1, code, "ADDIN ZOTERO_ITEM", vbBinaryCompare) > 0 Then
            Keep keys, objs, n, fld, fld.Code.Start
        ElseIf InStr(1, code, "ADDIN ZOTERO_BIBL", vbBinaryCompare) > 0 Then
            If bib Is Nothing Then Set bib = fld
        End If
    Next fld
    KeepZoteroNotes ActiveDocument.Footnotes, 0.25, keys, objs, n
    KeepZoteroNotes ActiveDocument.Endnotes, 0.5, keys, objs, n
    Set flds = Kept(keys, objs, n)
    If flds.Count = 0 And bib Is Nothing Then
        MsgBox "No Zotero citations were found in this document.", vbInformation, APP_TITLE
        Exit Sub
    End If
    msg = "Convert " & flds.Count & " Zotero citation(s)"
    If Not bib Is Nothing Then msg = msg & " and the Zotero bibliography"
    msg = msg & " to Pith citations?" & vbLf & vbLf & "Zotero will no longer update them. If you may need the Zotero version again, " & _
          "save a copy of this document first. Edit > Undo takes the change back."
    If MsgBox(msg, vbOKCancel + vbQuestion, APP_TITLE) <> vbOK Then Exit Sub

    codes = "["
    For i = 1 To flds.Count
        If i > 1 Then codes = codes & ","
        codes = codes & J(flds(i).Code.Text)
    Next i
    codes = codes & "]"
    lines = BridgeLines("{""cmd"":""zotero"",""codes"":" & codes & ",""prefs"":" & J(ZoteroPrefs()) & ",""store"":" & J(StoreXml()) & "}", ok)
    If Not ok Then Exit Sub
    If flds.Count > 0 Then ReDim ids(1 To flds.Count)
    For i = 1 To UBound(lines)
        f = Split(lines(i), vbTab)
        Select Case f(0)
            Case "Z"
                ids(CLng(f(1)) + 1) = U(f(2))
            Case "M"
                summary = U(f(1))
            Case "S"
                newStore = U(f(1))
        End Select
    Next i
    If newStore = "" Then Exit Sub

    BeginUndo "Pith Convert Zotero"
    On Error GoTo Failed
    ' the data goes in first, so a citation that was converted before a failure has its data
    SaveStore newStore
    Application.ScreenUpdating = False
    ' back to front (reading order runs forward inside each story),
    ' so that converting one field does not move the ones before it in its story
    For i = flds.Count To 1 Step -1
        If ids(i) <> "" Then ZoteroToControl flds(i), ids(i)
    Next i
    If Not bib Is Nothing Then
        If Bibliographies().Count = 0 Then ZoteroBibToControl bib
    End If
    Application.ScreenUpdating = True
    ok = DoRefresh("", "")
    EndUndo
    On Error GoTo 0
    If ok Then MsgBox summary, vbInformation, APP_TITLE
    Exit Sub
Failed:
    msg = Err.Description
    ShowScreen
    EndUndo
    MsgBox "Pith could not convert this document: " & msg & vbLf & vbLf & "Edit > Undo takes back what was changed.", vbExclamation, APP_TITLE
End Sub

' Inserts the bibliography as a block content control below the current paragraph of the main text.
' The control must never wrap the document's last paragraph mark (Word reports a type mismatch),
' so at the end of the document one more empty paragraph is left after it.
Public Sub PithAddBibliography()
    Dim para As Range, rng As Range, cc As ContentControl, pos As Long, msg As String
    If Not HasDocument() Then Exit Sub
    If Bibliographies().Count > 0 Then
        MsgBox "This document already has a Pith bibliography. Click Refresh to update it.", vbInformation, APP_TITLE
        Exit Sub
    End If
    If Selection.Range.StoryType <> wdMainTextStory Then
        MsgBox "Put the cursor in the main text, where the bibliography should go.", vbInformation, APP_TITLE
        Exit Sub
    End If
    BeginUndo "Pith Bibliography"
    On Error GoTo Failed
    Set para = Selection.Paragraphs(1).Range
    pos = para.End
    If pos >= ActiveDocument.Content.End Then para.InsertParagraphAfter
    para.InsertParagraphAfter
    Set rng = ActiveDocument.Range(pos, pos).Paragraphs(1).Range
    Set cc = ActiveDocument.ContentControls.Add(wdContentControlRichText, rng)
    cc.Tag = BIB_TAG
    cc.Title = APP_TITLE
    If Not DoRefresh("", "") Then DropBibliography cc, pos
    EndUndo
    Exit Sub
Failed:
    msg = Err.Description
    If Not cc Is Nothing Then DropBibliography cc, pos
    EndUndo
    MsgBox "Pith could not add the bibliography here: " & msg, vbExclamation, APP_TITLE
End Sub

' Takes a bibliography that could not be filled out again, with the paragraph made for it.
Private Sub DropBibliography(cc As ContentControl, ByVal pos As Long)
    Dim r As Range
    DropControl cc
    On Error Resume Next
    Set r = ActiveDocument.Range(pos, pos).Paragraphs(1).Range
    If Len(r.Text) = 1 And r.End < ActiveDocument.Content.End Then r.Delete
End Sub

Public Sub PithOpen()
    Dim lines As Variant, ok As Boolean
    lines = BridgeLines("{""cmd"":""show""}", ok)
End Sub

' ---------- check ----------

' Whether a story (main text, footnotes, endnotes) has tracked changes. The document's own list
' leaves out the notes. A story that is not there raises an error; then say yes, and each control
' is looked at by itself.
Private Function StoryTracked(ByVal story As Long) As Boolean
    On Error GoTo Unsure
    If story = wdMainTextStory Then
        StoryTracked = (ActiveDocument.Revisions.Count > 0)
    Else
        StoryTracked = (ActiveDocument.StoryRanges(story).Revisions.Count > 0)
    End If
    Exit Function
Unsure:
    StoryTracked = True
End Function

' What a control shows now, as JSON; null where it has tracked changes (Range.Text then also
' has the deleted words, so it cannot be compared).
Private Function ShownText(cc As ContentControl, ByVal tracked As Boolean) As String
    If tracked Then
        If cc.Range.Revisions.Count > 0 Then
            ShownText = "null"
            Exit Function
        End If
    End If
    ShownText = J(cc.Range.Text)
End Function

' dynamicMenu getContent: one line for each citation problem Pith found (or that there are none).
' Choosing a line goes to the citation; its tag says which one ("" = nowhere to go).
Public Sub PithCheckMenu(ByVal control As Object, ByRef content As Variant)
    Dim menuXml As String, payload As String, tags() As String, texts() As String, shown() As String
    Dim ccs As Collection, bibs As Collection, cc As ContentControl, changed(1 To 3) As Boolean
    Dim lines As Variant, ok As Boolean, i As Long, f() As String
    menuXml = "<menu xmlns=""http://schemas.microsoft.com/office/2006/01/customui"">"
    If Documents.Count = 0 Then
        content = menuXml & "<button id=""PithCheckNoDoc"" label=""Open a document first"" enabled=""false""/></menu>"
        Exit Sub
    End If
    On Error GoTo Failed
    Set ccs = Citations()
    If ccs.Count = 0 Then
        content = menuXml & "<button id=""PithCheckEmpty"" label=""No Pith citations"" enabled=""false""/></menu>"
        Exit Sub
    End If
    ' main text 1, footnotes 2, endnotes 3: the numbers Word gives these stories
    changed(wdMainTextStory) = StoryTracked(wdMainTextStory)
    changed(wdFootnotesStory) = StoryTracked(wdFootnotesStory)
    changed(wdEndnotesStory) = StoryTracked(wdEndnotesStory)
    ReDim tags(1 To ccs.Count)
    ReDim texts(1 To ccs.Count)
    For Each cc In ccs
        i = i + 1
        tags(i) = J(cc.Tag)
        texts(i) = ShownText(cc, changed(cc.Range.StoryType))
    Next cc
    Set bibs = Bibliographies()
    If bibs.Count > 0 Then ReDim shown(1 To bibs.Count)
    For i = 1 To bibs.Count
        shown(i) = ShownText(bibs(i), changed(wdMainTextStory))
    Next i
    payload = "{""cmd"":""check"",""store"":" & J(StoreXml()) & ",""tags"":" & JsonList(tags, ccs.Count) & ",""texts"":" & JsonList(texts, ccs.Count) & ",""bibs"":" & JsonList(shown, bibs.Count) & "}"
    lines = BridgeLines(payload, ok)
    If ok Then
        For i = 1 To UBound(lines)
            f = Split(lines(i), vbTab)
            If f(0) = "K" Then
                menuXml = menuXml & "<button id=""PithCheck" & i & """ label=""" & XmlLabel(U(f(2))) & """"
                If f(1) = "" Then
                    menuXml = menuXml & " enabled=""false""/>"
                Else
                    menuXml = menuXml & " tag=""" & f(1) & """ onAction=""PithMain.PithCheckChosen""/>"
                End If
            End If
        Next i
    Else
        menuXml = menuXml & "<button id=""PithCheckNone"" label=""Pith is not available"" enabled=""false""/>"
    End If
    content = menuXml & "</menu>"
    Exit Sub
Failed:
    content = "<menu xmlns=""http://schemas.microsoft.com/office/2006/01/customui""><button id=""PithCheckFailed"" label=""Pith could not read this document"" enabled=""false""/></menu>"
End Sub

Public Sub PithCheckChosen(ByVal control As Object)
    Dim c As Collection, n As Long, cc As ContentControl, r As Range
    If Not HasDocument() Then Exit Sub
    On Error GoTo Failed
    If control.Tag = "B" Then
        Set c = Bibliographies()
        n = 1
    Else
        Set c = Citations()
        n = CLng(control.Tag) + 1
    End If
    If n > c.Count Then Exit Sub
    Set cc = c(n)
    Set r = cc.Range
    ' the bibliography can be pages long: go to where it starts
    If control.Tag = "B" Then r.Collapse wdCollapseStart
    r.Select
    Exit Sub
Failed:
    MsgBox "Pith could not go to this citation: " & Err.Description, vbExclamation, APP_TITLE
End Sub

' ---------- final copy ----------

' With background saving on, Save comes back before the file is written.
Private Sub WaitForSave()
    Dim app As Object, i As Long, n As Long
    On Error Resume Next
    Set app = Application
    For i = 1 To 20000
        n = 0
        n = app.BackgroundSavingStatus
        If n = 0 Then Exit For
        DoEvents
    Next i
End Sub

' Final Copy: Pith reads the saved file and writes a new one beside it, with the citations and the
' bibliography as plain text and without the Pith data. This document is only saved (and only after
' asking), never changed. The copy is opened the way a formatted copy is (see PithFormatChosen):
' by Pith, asked for in a second call when this macro is done.
Public Sub PithFinalCopy()
    Dim lines As Variant, ok As Boolean, i As Long, f() As String, copyId As String, msg As String
    If Not HasDocument() Then Exit Sub
    On Error GoTo Failed
    If ActiveDocument.Path = "" Then
        MsgBox "Save this document first.", vbInformation, APP_TITLE
        Exit Sub
    End If
    ' both are checked before asking to save: a refusal must not come after the document was changed
    If InCloud() Then
        MsgBox "Final Copy needs a file on this Mac. Save a copy of this document on this Mac first.", vbInformation, APP_TITLE
        Exit Sub
    End If
    If LCase$(Right$(ActiveDocument.FullName, 5)) <> ".docx" Then
        MsgBox "Final Copy needs a .docx file. Save as .docx first.", vbInformation, APP_TITLE
        Exit Sub
    End If
    If Not ActiveDocument.Saved Then
        If MsgBox("Save your changes to this document first?", vbOKCancel + vbQuestion, APP_TITLE) <> vbOK Then Exit Sub
        ActiveDocument.Save
        WaitForSave
        If Not ActiveDocument.Saved Then
            MsgBox "This document could not be saved, so no copy was made.", vbExclamation, APP_TITLE
            Exit Sub
        End If
    End If
    lines = BridgeLines("{""cmd"":""final"",""path"":" & J(ActiveDocument.FullName) & "}", ok)
    If Not ok Then Exit Sub
    ' the copy is there; not being able to say so is no error
    On Error Resume Next
    For i = 1 To UBound(lines)
        f = Split(lines(i), vbTab)
        If f(0) = "F" Then
            Application.StatusBar = "Pith: saved " & U(f(1))
            copyId = U(f(2))
        End If
    Next i
    If Len(copyId) = 0 Then Exit Sub
    lines = BridgeLines("{""cmd"":""open"",""id"":" & J(copyId) & "}", ok)
    Exit Sub
Failed:
    msg = Err.Description
    MsgBox "Pith could not make the copy: " & msg, vbExclamation, APP_TITLE
End Sub
