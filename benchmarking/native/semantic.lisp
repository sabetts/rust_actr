(in-package :cl-user)

(defparameter *bench-semantic-categories* '("bird" "animal" "fish"))

(defun bench-semantic-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed))

(defun bench-semantic-block (config)
  (declare (ignore config))
  (loop for category in *bench-semantic-categories*
        collect
        (let ((reset-started (bench-now-ns)))
          (reset)
          (let ((reset-ns (bench-elapsed-ns reset-started))
                (setup-started (bench-now-ns)))
            (mod-focus-fct (list 'category (intern (string-upcase category))))
            (let ((setup-ns (bench-elapsed-ns setup-started))
                  (run-started (bench-now-ns)))
              (run 10.0)
              (let ((run-ns (bench-elapsed-ns run-started)))
                (let ((judgment (buffer-slot-value 'goal 'judgment)))
                  (bench-time-trial reset-ns setup-ns run-ns
                                    (and judgment (string judgment))))))))))
