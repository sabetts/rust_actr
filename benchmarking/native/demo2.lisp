(in-package :cl-user)

(defparameter *bench-demo2-letters*
  '("B" "C" "D" "F" "G" "H" "J" "K" "L" "M" "N"
    "P" "Q" "R" "S" "T" "V" "W" "X" "Y" "Z"))

(defvar *bench-demo2-response* nil)
(defvar *bench-demo2-window* nil)

(defun bench-demo2-respond (model key)
  (declare (ignore model))
  (setf *bench-demo2-response* key)
  (clear-exp-window))

(defun bench-demo2-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "demo2-key-press" 'bench-demo2-respond
                     "Demo2 benchmark key output monitor")
  (monitor-act-r-command "output-key" "demo2-key-press"))

(defun bench-demo2-block (config)
  (declare (ignore config))
  (let ((letters (permute-list (copy-list *bench-demo2-letters*))))
    (loop for letter in letters
          collect
          (let ((reset-started (bench-now-ns)))
            (reset)
            (let ((reset-ns (bench-elapsed-ns reset-started))
                  (setup-started (bench-now-ns)))
              (setf *bench-demo2-window*
                    (open-exp-window "Letter recognition" :visible nil))
              (add-text-to-exp-window *bench-demo2-window* letter :x 125 :y 150)
              (install-device *bench-demo2-window*)
              (setf *bench-demo2-response* nil)
              (let ((setup-ns (bench-elapsed-ns setup-started))
                    (run-started (bench-now-ns)))
                (run 10.0)
                (let ((run-ns (bench-elapsed-ns run-started)))
                  (bench-time-trial reset-ns setup-ns run-ns
                                    *bench-demo2-response*))))))))
