(in-package :cl-user)

(defparameter *bench-siegler-problems*
  '((1 1) (1 2) (1 3) (2 2) (2 3) (3 3)))

(defvar *bench-siegler-response* nil)

(defun bench-siegler-record-speech (model text)
  (declare (ignore model))
  (setf *bench-siegler-response* text))

(defun bench-siegler-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "siegler-response" 'bench-siegler-record-speech
                     "Siegler benchmark speech output monitor")
  (monitor-act-r-command "output-speech" "siegler-response"))

(defun bench-siegler-trial (first second)
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let ((reset-ns (bench-elapsed-ns reset-started))
          (setup-started (bench-now-ns)))
      (install-device (list "speech" "microphone"))
      (setf *bench-siegler-response* nil)
      (new-digit-sound first)
      (new-digit-sound second .75)
      (let ((setup-ns (bench-elapsed-ns setup-started))
            (run-started (bench-now-ns)))
        (run 30.0)
        (let ((run-ns (bench-elapsed-ns run-started)))
          (list :reset-ns reset-ns
                :setup-ns setup-ns
                :run-ns run-ns
                :model-time (get-time t)
                :outcome *bench-siegler-response*
                :problem (format nil "~d+~d" first second)))))))

(defun bench-siegler-block (config)
  (declare (ignore config))
  (loop for (first second) in *bench-siegler-problems*
        collect (bench-siegler-trial first second)))
