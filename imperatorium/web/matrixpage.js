// -- the Chat Matrix in its own window --------------------------------------------
// Popped out of the main window (Pop out, where the matrix shows there), so
// it can sit on another screen. Close it to have the matrix back: the
// Matrix Button then shows it where the chat goes again.
const matrixPop = poppedOut("matrix");
matrixHost.open = sid => matrixPop.open(sid);
// A restarted dispatcher is noticed when the stream reconnects, and the look
// follows a change in Settings through /api/health.
matrixHost.reopened = () => checkBoot(() => location.reload());
whileVisible(10000, () => checkBoot(() => location.reload()));
matrixShow(true);
