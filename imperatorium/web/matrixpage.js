// -- the Chat Matrix in its own window --------------------------------------------
// Popped out of the main window (Pop out, where the matrix shows there), so
// it can sit on another screen. Back to main window closes it and shows the
// matrix where the chat goes again.
const matrixPop = poppedOut("matrix");
matrixHost.open = sid => matrixPop.open(sid);
// A restarted dispatcher is noticed when the stream reconnects, and the look
// follows a change in Settings through /api/health.
matrixHost.reopened = () => checkBoot(() => location.reload());
whileVisible(10000, () => checkBoot(() => location.reload()));
$("#mxdock").onclick = () => matrixPop.dock();
matrixShow(true);
